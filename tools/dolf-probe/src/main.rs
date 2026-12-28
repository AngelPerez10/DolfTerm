//! `dolf-probe`: runs a shell or program in a session, optionally types some input, and prints
//! the final screen text. Developer tool; also lists the discovered shells.
#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use dolf_config::{ClipboardSetting, Config, load_or_default};
use dolf_platform::console::accept_ctrl_c;
use dolf_platform::{
    RealSystem, default_shell, discover_shells, harden_process, os, paths, resolve_executable,
};
use dolf_session::{ExitStatus, Program, Session, SessionEvent, SessionId, SessionSpec};
use dolf_term::{ClipboardPolicy, GridSize, MAX_COLS, MAX_ROWS, TerminalConfig};

const EXIT_USAGE: u8 = 2;
const EXIT_UNSUPPORTED_OS: u8 = 3;
const EXIT_TIMEOUT: u8 = 124;
const DEFAULT_TIMEOUT_MS: u64 = 10_000;
const INPUT_DELAY: Duration = Duration::from_millis(300);
/// Longest wait honoured; larger values are capped so the deadline cannot overflow.
const MAX_TIMEOUT: Duration = Duration::from_hours(24);
const DEFAULT_SIZE: (u16, u16) = (120, 30);

// The configuration accepts exactly the scrollback the terminal keeps (`dolf-config` must not
// depend on `dolf-term`, so the two limits are tied here, where both are visible).
const _: () = assert!(
    dolf_config::MAX_SCROLLBACK == dolf_term::MAX_SCROLLBACK_LINES,
    "dolf-config and dolf-term scrollback limits differ"
);

#[derive(Debug, PartialEq, Eq)]
enum Command {
    ListShells,
    Run(RunArgs),
}

#[derive(Debug, PartialEq, Eq)]
struct RunArgs {
    shell: Option<String>,
    program: Option<String>,
    size: (u16, u16),
    timeout_ms: u64,
    input: Option<Vec<u8>>,
    extra: Vec<OsString>,
}

/// Decodes `\r`, `\n`, `\e` and `\\`; any other escape is an error.
fn unescape(text: &str) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match chars.next() {
            Some('r') => out.push(b'\r'),
            Some('n') => out.push(b'\n'),
            Some('e') => out.push(0x1b),
            Some('\\') => out.push(b'\\'),
            Some(other) => bail!("unsupported escape `\\{other}` in --input"),
            None => bail!("dangling `\\` at the end of --input"),
        }
    }
    Ok(out)
}

fn parse_size(text: &str) -> Result<(u16, u16)> {
    let (c, r) = text
        .split_once('x')
        .context("--size must look like <COLS>x<ROWS>")?;
    let cols: u16 = c.parse().context("invalid columns in --size")?;
    let rows: u16 = r.parse().context("invalid rows in --size")?;
    if !(1..=MAX_COLS).contains(&cols) || !(1..=MAX_ROWS).contains(&rows) {
        bail!("--size must be within 1x1 and {MAX_COLS}x{MAX_ROWS}");
    }
    Ok((cols, rows))
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Command> {
    let mut it = args.into_iter();
    let mut run = RunArgs {
        shell: None,
        program: None,
        size: DEFAULT_SIZE,
        timeout_ms: DEFAULT_TIMEOUT_MS,
        input: None,
        extra: Vec::new(),
    };
    let mut list = false;
    while let Some(arg) = it.next() {
        let flag = arg.to_str().context("arguments must be valid Unicode")?;
        let mut value = |name: &str| -> Result<String> {
            it.next()
                .with_context(|| format!("{name} needs a value"))?
                .into_string()
                .map_err(|_| anyhow!("{name} value must be valid Unicode"))
        };
        match flag {
            "--list-shells" => list = true,
            "--shell" => run.shell = Some(value("--shell")?),
            "--program" => run.program = Some(value("--program")?),
            "--size" => run.size = parse_size(&value("--size")?)?,
            "--timeout-ms" => {
                run.timeout_ms = value("--timeout-ms")?
                    .parse()
                    .context("invalid --timeout-ms")?;
            }
            "--input" => run.input = Some(unescape(&value("--input")?)?),
            "--" => {
                run.extra = it.by_ref().collect();
                break;
            }
            other => bail!("unknown argument `{other}`"),
        }
    }
    if list {
        if run.shell.is_some() || run.program.is_some() || run.input.is_some() {
            bail!("--list-shells cannot be combined with other options");
        }
        return Ok(Command::ListShells);
    }
    if run.shell.is_some() && run.program.is_some() {
        bail!("--shell and --program are mutually exclusive");
    }
    Ok(Command::Run(run))
}

fn deadline_after(start: Instant, timeout_ms: u64) -> Instant {
    start + Duration::from_millis(timeout_ms).min(MAX_TIMEOUT)
}

fn list_shells() {
    for p in discover_shells(&RealSystem) {
        let mut line = format!("{}\t{}", p.name, p.program.display());
        for a in &p.args {
            line.push(' ');
            line.push_str(&a.to_string_lossy());
        }
        println!("{line}");
    }
}

/// Program and arguments to launch; errors are usage errors.
fn choose_program(opts: &RunArgs, config_shell: Option<&str>) -> Result<(PathBuf, Vec<OsString>)> {
    let (program, mut cmd_args) = if let Some(name) = &opts.program {
        let path = resolve_executable(name.as_ref(), &RealSystem).map_err(|e| anyhow!("{e}"))?;
        (path, Vec::new())
    } else {
        let shells = discover_shells(&RealSystem);
        let profile = match &opts.shell {
            Some(name) => shells
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(name))
                .with_context(|| format!("no shell named `{name}`; see --list-shells"))?,
            None => {
                default_shell(&shells, config_shell).context("no shell found on this system")?
            }
        };
        (profile.program.clone(), profile.args.clone())
    };
    cmd_args.extend(opts.extra.iter().cloned());
    Ok((program, cmd_args))
}

fn exit_code(status: &ExitStatus) -> u8 {
    match status {
        ExitStatus::Exited(n) => u8::try_from(*n).unwrap_or(1),
        ExitStatus::Killed | ExitStatus::Failed(_) => 1,
    }
}

fn load_config() -> Config {
    let Some(path) = paths::config_file() else {
        return Config::default();
    };
    let (config, err) = load_or_default(&path);
    if let Some(e) = err {
        // `Display` is content-free; the parser detail is deliberately never printed.
        eprintln!("warning: configuration ignored: {e}");
    }
    config
}

fn run(opts: &RunArgs) -> Result<u8> {
    let config = load_config();
    let (program, cmd_args) = choose_program(opts, config.default_shell.as_deref())?;
    let (tx, rx) = mpsc::channel();
    let spec = SessionSpec {
        program: Program {
            path: program,
            args: cmd_args,
        },
        then: None,
        cwd: None,
        size: GridSize::new(opts.size.0, opts.size.1),
        terminal: TerminalConfig {
            scrollback_lines: config.scrollback_lines,
            clipboard: match config.clipboard {
                ClipboardSetting::Disabled => ClipboardPolicy::Disabled,
                ClipboardSetting::CopyOnly => ClipboardPolicy::CopyOnly,
            },
        },
    };
    let id = SessionId(1);
    let session = Session::spawn(id, spec, tx).context("cannot start the session")?;
    let start = Instant::now();
    let deadline = deadline_after(start, opts.timeout_ms);
    let mut pending_input = opts.input.clone();
    let mut exit = None;
    while exit.is_none() {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let mut wake = deadline;
        if pending_input.is_some() {
            let due = start + INPUT_DELAY;
            if now >= due {
                if let Some(bytes) = pending_input.take() {
                    session.write(bytes).context("cannot send input")?;
                }
                continue;
            }
            wake = wake.min(due);
        }
        match rx.recv_timeout(wake.saturating_duration_since(now)) {
            Ok(SessionEvent::Exited(sid, status)) if sid == id => exit = Some(status),
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let screen = session.with_terminal(|t| t.screen_text());
    let code = exit.as_ref().map_or(EXIT_TIMEOUT, exit_code);
    let _ = session.close();
    print!("{screen}");
    if !screen.ends_with('\n') {
        println!();
    }
    Ok(code)
}

fn main() -> ExitCode {
    if let Err(e) = harden_process() {
        eprintln!("warning: process hardening failed: {e}");
    }
    if let Err(e) = accept_ctrl_c() {
        eprintln!("warning: Ctrl+C may not work: {e}");
    }
    if os::check_supported_os().is_err() {
        eprintln!(
            "DolfTerm requires Windows 11 22H2 (build 22621) or later; this system is build {}.",
            os::windows_build()
        );
        return ExitCode::from(EXIT_UNSUPPORTED_OS);
    }
    let filter = std::env::var("DOLFTERM_LOG").ok();
    let _log =
        paths::log_dir().and_then(
            |dir| match dolf_diag::init(&dir, "info", filter.as_deref()) {
                Ok(guard) => Some(guard),
                Err(e) => {
                    eprintln!("warning: logging disabled: {e}");
                    None
                }
            },
        );
    dolf_diag::install_panic_hook();
    let outcome = parse_args(std::env::args_os().skip(1)).and_then(|cmd| match cmd {
        Command::ListShells => {
            list_shells();
            Ok(0)
        }
        Command::Run(r) => run(&r),
    });
    match outcome {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(a: &[&str]) -> Result<Command> {
        parse_args(a.iter().map(OsString::from))
    }

    #[test]
    fn list_shells_flag() {
        assert_eq!(parse(&["--list-shells"]).unwrap(), Command::ListShells);
    }

    #[test]
    fn defaults_and_full_run() {
        let Command::Run(r) = parse(&[]).unwrap() else {
            panic!()
        };
        assert_eq!((r.size, r.timeout_ms, r.input), ((120, 30), 10_000, None));
        let Command::Run(r) = parse(&[
            "--shell",
            "Git Bash",
            "--size",
            "80x24",
            "--timeout-ms",
            "500",
            "--input",
            "a\\r\\e\\\\\\n",
            "--",
            "-x",
            "y",
        ])
        .unwrap() else {
            panic!()
        };
        assert_eq!(r.shell.as_deref(), Some("Git Bash"));
        assert_eq!((r.size, r.timeout_ms), ((80, 24), 500));
        assert_eq!(r.input.unwrap(), b"a\r\x1b\\\n");
        assert_eq!(r.extra, vec![OsString::from("-x"), OsString::from("y")]);
    }

    #[test]
    fn size_limits_are_inclusive() {
        let Command::Run(r) = parse(&["--size", "1000x500"]).unwrap() else {
            panic!()
        };
        assert_eq!(r.size, (1000, 500));
    }

    #[test]
    fn huge_timeout_does_not_overflow() {
        let Command::Run(r) = parse(&["--timeout-ms", "18446744073709551615"]).unwrap() else {
            panic!()
        };
        let start = Instant::now();
        assert!(deadline_after(start, r.timeout_ms) > start);
    }

    #[test]
    fn rejects_bad_usage() {
        for bad in [
            &["--bogus"][..],
            &["--input", "\\t"],
            &["--input", "x\\"],
            &["--size", "0x10"],
            &["--size", "80"],
            &["--size", "1001x10"],
            &["--size", "10x501"],
            &["--timeout-ms", "abc"],
            &["--shell"],
            &["--shell", "a", "--program", "b"],
            &["--list-shells", "--shell", "a"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should be a usage error");
        }
    }
}
