//! The installer of `DolfTerm`, and its uninstaller: one file, for this user alone, without an
//! administrator, network or scripts (S32). `cargo xtask dist` builds it.
#![cfg_attr(not(test), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod files;
mod install;
mod places;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use dolf_window::{ask, show_error, show_info};

use files::is_same;
use install::{Carried, SetupError, install, installed, uninstall};
use places::Places;

const TITLE: &str = "DolfTerm";

const CARRIED: Carried<'static> = Carried {
    version: env!("CARGO_PKG_VERSION"),
    program: include_bytes!(concat!(env!("OUT_DIR"), "/program.bin")),
    notices: include_bytes!(concat!(env!("OUT_DIR"), "/notices.txt")),
};

/// What the command line asks.
#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    uninstall: bool,
    /// Without any box: only the exit code says how it went.
    quiet: bool,
    /// Debug builds only: a folder to use instead of the places of the user.
    test_places: Option<PathBuf>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    // One option of debug builds takes a value.
    #[allow(clippy::while_let_on_iterator)]
    while let Some(arg) = args.next() {
        match arg.as_str() {
            #[cfg(debug_assertions)]
            "--test-places" => options.test_places = args.next().map(PathBuf::from),
            "--uninstall" => options.uninstall = true,
            "--quiet" => options.quiet = true,
            _ => return Err("Usage: dolfterm-setup [--uninstall] [--quiet]".to_owned()),
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    // As in the app: this runs from the folder of downloads, where anyone may have left a DLL.
    let _ = dolf_platform::harden_process();
    let _ = dolf_platform::harden_gui_process();
    let args = std::env::args_os().skip(1);
    let options = match parse(args.map(|arg| arg.to_string_lossy().into_owned())) {
        Ok(options) => options,
        Err(usage) => {
            show_error(TITLE, &usage);
            return ExitCode::from(2);
        }
    };
    let places = match &options.test_places {
        Some(dir) => Some(Places::under(dir)),
        None => Places::of_user(),
    };
    let (Some(places), Ok(own)) = (places, std::env::current_exe()) else {
        return fail(&options, "Windows does not say where your programs go.");
    };
    // Else the folder of the program could not be removed while it is this one's.
    let _ = std::env::set_current_dir(std::env::temp_dir());
    // The uninstaller opened by hand, without options, must not install.
    let done = if options.uninstall || is_same(&own, &places.uninstaller()) {
        run_uninstall(&options, &places, &own)
    } else {
        run_install(&options, &places, &own)
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => fail(&options, &err.to_string()),
    }
}

fn fail(options: &Options, why: &str) -> ExitCode {
    if !options.quiet {
        show_error(TITLE, why);
    }
    ExitCode::FAILURE
}

fn run_install(options: &Options, places: &Places, own: &Path) -> Result<(), SetupError> {
    let question = question(CARRIED.version, installed(places).as_deref(), &places.app);
    if !options.quiet && !ask(TITLE, &question) {
        return Ok(());
    }
    install(places, CARRIED, own)?;
    if !options.quiet && ask(TITLE, "DolfTerm is installed. Open it now?") {
        let _ = Command::new(places.program()).spawn();
    }
    Ok(())
}

/// What is asked before installing `version` in `folder`, where `installed` may be.
fn question(version: &str, installed: Option<&str>, folder: &Path) -> String {
    let what = match installed {
        Some(installed) if installed != version => {
            format!("Replace DolfTerm {installed} with {version}?")
        }
        _ => format!("Install DolfTerm {version} for your user?"),
    };
    let folder = folder.display();
    format!("{what}\n\nIt goes in {folder} and in the Start menu.")
}

fn run_uninstall(options: &Options, places: &Places, own: &Path) -> Result<(), SetupError> {
    let question = "Remove DolfTerm from your user?\n\nYour settings and usage data stay.";
    if !options.quiet && !ask(TITLE, question) {
        return Ok(());
    }
    uninstall(places, own)?;
    if !options.quiet {
        show_info(TITLE, "DolfTerm was removed.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_known_options_are_taken() {
        let parsed = |args: &[&str]| parse(args.iter().map(|&arg| arg.to_owned()));
        assert_eq!(parsed(&[]), Ok(Options::default()));
        let both = Options {
            uninstall: true,
            quiet: true,
            test_places: None,
        };
        assert_eq!(parsed(&["--uninstall", "--quiet"]), Ok(both));
        assert!(parsed(&["--uninstal"]).is_err());
        assert!(parsed(&["C:\\"]).is_err());
    }

    /// Also when the one there is newer: that is for the user to see.
    #[test]
    fn it_says_which_version_is_replaced() {
        let asked = |installed| question("0.1.0", installed, Path::new(r"C:\Programs\DolfTerm"));
        assert!(asked(None).starts_with("Install DolfTerm 0.1.0 for"));
        assert!(asked(Some("0.1.0")).starts_with("Install DolfTerm 0.1.0 for"));
        assert!(asked(Some("0.2.0")).starts_with("Replace DolfTerm 0.2.0 with 0.1.0?"));
        assert!(asked(None).contains(r"C:\Programs\DolfTerm"));
    }
}
