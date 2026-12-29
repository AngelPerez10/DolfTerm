//! `dolfterm`: the `DolfTerm` window app (phase 3.1, one terminal tab).
//!
//! Start-up: process hardening (`harden_process`, then the GUI mitigations), the Windows version
//! check, logging, the configuration (`--config <file.toml>` or the user's file) and then the
//! window app in [`app`]. A panic in the UI thread is caught here and every session is closed
//! before the process ends (security rule S7).
#![cfg_attr(not(test), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod agent_cli;
mod app;
mod claude_status;
mod host;
mod metrics;
mod shell;

use std::ffi::OsString;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
#[cfg(debug_assertions)]
use std::time::Duration;

use anyhow::{Context, bail};
use dolf_config::{Config, ConfigError, load_or_default};
use dolf_platform::{harden_gui_process, harden_process, os, paths};
use dolf_window::show_error;
use tracing::{error, info, warn};

const CAPTION: &str = "DolfTerm";
const EXIT_FATAL: u8 = 1;
const EXIT_USAGE: u8 = 2;
/// Exit code after a panic in the UI thread (the Rust convention).
const EXIT_PANIC: u8 = 101;
const USAGE: &str =
    "Usage: dolfterm [--config <file.toml>] [--log-dir <dir>] [--metrics-dir <dir>]";

/// Command-line options. Test and measurement modes are flags, never environment variables,
/// which the shell would inherit (security rule S3).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Options {
    /// Configuration file to use instead of the user's.
    pub(crate) config: Option<PathBuf>,
    /// Measurement mode (`--metrics-dir`): absolute path of an existing directory.
    pub(crate) metrics_dir: Option<PathBuf>,
    /// Log directory instead of the user's (`--log-dir`): absolute path of an existing directory.
    pub(crate) log_dir: Option<PathBuf>,
    /// Debug builds only: make the UI thread panic after this long (test of S7).
    #[cfg(debug_assertions)]
    pub(crate) test_panic_after: Option<Duration>,
    /// Debug builds only (`--test-host-dir`, security rule S10): the clipboard and the dialogs
    /// are files in this directory (absolute, existing) instead of the real ones.
    #[cfg(debug_assertions)]
    pub(crate) test_host_dir: Option<PathBuf>,
    /// Debug builds only (`--test-state-dir`): `state.toml` lives in this directory (absolute,
    /// existing) instead of `%LOCALAPPDATA%\DolfTerm`, so the end-to-end tests that run without
    /// the test host never read or write the user's file. Release builds reject the flag.
    #[cfg(debug_assertions)]
    pub(crate) test_state_dir: Option<PathBuf>,
    /// Debug builds only (`--dev-usage-fixture`, security rule S24): Agent usage shows sample
    /// data, for visual review and image tests. Release builds reject the flag.
    #[cfg(debug_assertions)]
    pub(crate) dev_usage_fixture: bool,
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> anyhow::Result<Options> {
    let mut it = args.into_iter();
    let mut options = Options::default();
    while let Some(arg) = it.next() {
        let flag = arg.to_str().context("arguments must be valid Unicode")?;
        match flag {
            "--config" => {
                if options.config.is_some() {
                    bail!("--config given more than once");
                }
                let value = it
                    .next()
                    .filter(|v| !v.is_empty())
                    .context("--config needs a file")?;
                options.config = Some(PathBuf::from(value));
            }
            "--metrics-dir" => set_dir(&mut options.metrics_dir, flag, it.next())?,
            "--log-dir" => set_dir(&mut options.log_dir, flag, it.next())?,
            #[cfg(debug_assertions)]
            "--test-panic-after-ms" => {
                let ms: u64 = it
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .context("--test-panic-after-ms needs a value")?
                    .parse()
                    .context("invalid --test-panic-after-ms")?;
                options.test_panic_after = Some(Duration::from_millis(ms));
            }
            #[cfg(debug_assertions)]
            "--test-host-dir" => set_dir(&mut options.test_host_dir, flag, it.next())?,
            #[cfg(debug_assertions)]
            "--test-state-dir" => set_dir(&mut options.test_state_dir, flag, it.next())?,
            #[cfg(debug_assertions)]
            "--dev-usage-fixture" => {
                if options.dev_usage_fixture {
                    bail!("--dev-usage-fixture given more than once");
                }
                options.dev_usage_fixture = true;
            }
            other => bail!("unknown argument `{other}`"),
        }
    }
    Ok(options)
}

/// Sets a directory option (`--metrics-dir`, `--log-dir`, `--test-host-dir`,
/// `--test-state-dir`): given once, an absolute path to an existing directory (security rule
/// S3). The usage error never repeats the path.
fn set_dir(slot: &mut Option<PathBuf>, flag: &str, value: Option<OsString>) -> anyhow::Result<()> {
    if slot.is_some() {
        bail!("{flag} given more than once");
    }
    let path = PathBuf::from(
        value
            .filter(|v| !v.is_empty())
            .with_context(|| format!("{flag} needs a directory"))?,
    );
    if !path.is_absolute() {
        bail!("{flag} needs an absolute path");
    }
    if !path.is_dir() {
        bail!("{flag} needs an existing directory");
    }
    *slot = Some(path);
    Ok(())
}

/// Content-free name of a configuration error, for the log (the `Display` of some variants
/// contains the file path).
fn config_error_kind(err: &ConfigError) -> &'static str {
    match err {
        ConfigError::Io { .. } => "unreadable",
        ConfigError::TooLarge { .. } => "too large",
        ConfigError::Parse { .. } => "invalid TOML",
        ConfigError::Invalid(_) => "invalid value",
    }
}

/// The configuration from `path` (`--config`), else from the user's file; defaults on any error.
fn load_config(path: Option<&Path>) -> Config {
    let Some(path) = path.map(Path::to_path_buf).or_else(paths::config_file) else {
        return Config::default();
    };
    let (config, err) = load_or_default(&path);
    if let Some(err) = err {
        warn!(
            kind = config_error_kind(&err),
            "configuration ignored; using defaults"
        );
    }
    config
}

fn main() -> ExitCode {
    let hardening = [("process", harden_process()), ("gui", harden_gui_process())];
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(claude_status::FLAG)) {
        claude_status::receive();
        return ExitCode::SUCCESS;
    }
    if os::check_supported_os().is_err() {
        show_error(
            CAPTION,
            &format!(
                "DolfTerm requires Windows 11 22H2 (build 22621) or later; this system is build {}.",
                os::windows_build()
            ),
        );
        return ExitCode::from(EXIT_FATAL);
    }
    let options = match parse_args(std::env::args_os().skip(1)) {
        Ok(options) => options,
        Err(err) => {
            show_error(
                CAPTION,
                &format!(
                    "{err:#}

{USAGE}"
                ),
            );
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let filter = std::env::var("DOLFTERM_LOG").ok();
    // `--log-dir` (tests and benchmarks) keeps the user's log directory untouched.
    let _log = options
        .log_dir
        .clone()
        .or_else(paths::log_dir)
        .and_then(|dir| dolf_diag::init(&dir, "info", filter.as_deref()).ok());
    dolf_diag::install_panic_hook();
    for (what, result) in hardening {
        if let Err(err) = result {
            warn!(what, error = %err, "process hardening failed");
        }
    }
    let config = load_config(options.config.as_deref());
    let shared = Arc::new(app::Shared::default());
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| app::run(&config, &options, &shared)));
    // After a normal end, a fatal error or a panic alike: no session outlives the app.
    shared.shutdown();
    match outcome {
        Ok(Ok(())) => {
            info!("dolfterm exited");
            ExitCode::SUCCESS
        }
        Ok(Err(fatal)) => {
            error!(error = %fatal, "fatal error");
            show_error(CAPTION, &fatal.to_string());
            ExitCode::from(EXIT_FATAL)
        }
        Err(_) => {
            // The panic hook already logged the location and the payload length.
            error!("the UI thread panicked; sessions closed");
            ExitCode::from(EXIT_PANIC)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    fn parse(a: &[&str]) -> anyhow::Result<Options> {
        parse_args(a.iter().map(OsString::from))
    }

    #[test]
    fn config_flag_is_parsed() {
        assert_eq!(parse(&[]).unwrap().config, None);
        let o = parse(&["--config", r"C:\t\config.toml"]).unwrap();
        assert_eq!(o.config, Some(PathBuf::from(r"C:\t\config.toml")));
    }

    #[test]
    fn bad_usage_is_rejected() {
        for bad in [
            &["--bogus"][..],
            &["--config"],
            &["--config", ""],
            &["--config", "a", "--config", "b"],
            &["positional"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should be a usage error");
        }
    }

    #[test]
    fn config_flag_overrides_the_user_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "default_shell = \"Command Prompt\"\n").unwrap();
        let config = load_config(Some(&path));
        assert_eq!(config.default_shell.as_deref(), Some("Command Prompt"));
        // A missing file named on the command line gives the defaults, never the user's file.
        let missing = load_config(Some(Path::new(&dir.path().join("none.toml"))));
        assert_eq!(missing, dolf_config::Config::default());
    }

    /// Both directory flags take an absolute path to an existing directory, once.
    fn check_dir_flag(flag: &str, get: fn(&Options) -> Option<&Path>) {
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().to_str().unwrap();
        let ok = parse(&[flag, text]).unwrap();
        assert_eq!(get(&ok), Some(dir.path()));
        let file = dir.path().join("file.txt");
        std::fs::write(&file, "x").unwrap();
        let missing = dir.path().join("missing");
        for bad in [
            vec![flag],
            vec![flag, ""],
            // Relative, even when it exists.
            vec![flag, "."],
            vec![flag, "metrics"],
            vec![flag, missing.to_str().unwrap()],
            vec![flag, file.to_str().unwrap()],
            vec![flag, text, flag, text],
        ] {
            assert!(parse(&bad).is_err(), "{bad:?} should be a usage error");
        }
    }

    #[test]
    fn metrics_dir_must_be_absolute_and_existing() {
        assert_eq!(parse(&[]).unwrap().metrics_dir, None);
        check_dir_flag("--metrics-dir", |o| o.metrics_dir.as_deref());
    }

    #[test]
    fn log_dir_must_be_absolute_and_existing() {
        assert_eq!(parse(&[]).unwrap().log_dir, None);
        check_dir_flag("--log-dir", |o| o.log_dir.as_deref());
    }

    /// Security rule S10: the test host exists only in debug builds, and takes an absolute path
    /// to an existing directory.
    #[test]
    fn test_host_dir_must_be_absolute_and_existing() {
        #[cfg(debug_assertions)]
        {
            assert_eq!(parse(&[]).unwrap().test_host_dir, None);
            check_dir_flag("--test-host-dir", |o| o.test_host_dir.as_deref());
        }
        #[cfg(not(debug_assertions))]
        {
            let dir = tempfile::tempdir().unwrap();
            assert!(parse(&["--test-host-dir", dir.path().to_str().unwrap()]).is_err());
        }
    }

    /// The tests' own `state.toml` folder exists only in debug builds, and takes an absolute path
    /// to an existing directory; a release build rejects the flag as unknown.
    #[test]
    fn test_state_dir_is_debug_only() {
        #[cfg(debug_assertions)]
        {
            assert_eq!(parse(&[]).unwrap().test_state_dir, None);
            check_dir_flag("--test-state-dir", |o| o.test_state_dir.as_deref());
        }
        #[cfg(not(debug_assertions))]
        {
            let dir = tempfile::tempdir().unwrap();
            let err = parse(&["--test-state-dir", dir.path().to_str().unwrap()]).unwrap_err();
            assert!(err.to_string().contains("unknown argument"), "{err}");
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn test_panic_flag_exists_in_debug_builds() {
        let o = parse(&["--test-panic-after-ms", "250"]).unwrap();
        assert_eq!(
            o.test_panic_after,
            Some(std::time::Duration::from_millis(250))
        );
        assert!(parse(&["--test-panic-after-ms", "x"]).is_err());
    }

    /// Security rule S24: the sample data of Agent usage exists only in debug builds, behind
    /// `--dev-usage-fixture`; a release build rejects the flag as unknown.
    #[test]
    fn fixture_flag_is_debug_only() {
        #[cfg(debug_assertions)]
        {
            assert!(!parse(&[]).unwrap().dev_usage_fixture);
            assert!(parse(&["--dev-usage-fixture"]).unwrap().dev_usage_fixture);
            assert!(parse(&["--dev-usage-fixture", "--dev-usage-fixture"]).is_err());
        }
        #[cfg(not(debug_assertions))]
        {
            let err = parse(&["--dev-usage-fixture"]).unwrap_err();
            assert!(err.to_string().contains("unknown argument"), "{err}");
        }
    }
}
