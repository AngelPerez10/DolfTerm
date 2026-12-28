//! Shell and tool compatibility: each test types a command whose result is not part of the typed
//! text and waits for the result as a whole screen line. Missing tools are reported as `SKIP:`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::ffi::OsString;
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use dolf_platform::{RealSystem, ShellKind, ShellProfile, discover_shells, resolve_executable};
use dolf_session::{CLOSE_LIMIT, Program, Session, SessionId, SessionSpec};
use dolf_term::{GridSize, TerminalConfig};

const S10: u64 = 10;
const S15: u64 = 15;
const S20: u64 = 20;
const S60: u64 = 60;

fn profile_where(pred: impl Fn(&ShellProfile) -> bool) -> Option<ShellProfile> {
    discover_shells(&RealSystem).into_iter().find(|p| pred(p))
}

/// What to look for on the screen. Matching is per whole line so that typed text, prompts and
/// titles cannot satisfy it by accident.
enum Expect {
    /// A line whose trimmed text equals the token.
    Line(&'static str),
    /// A line whose trimmed text starts with the prefix.
    LineStart(&'static str),
}

impl Expect {
    fn matches(&self, screen: &str) -> bool {
        screen.lines().map(str::trim).any(|l| match self {
            Expect::Line(t) => l == *t,
            Expect::LineStart(t) => l.starts_with(t),
        })
    }
}

/// App Execution Aliases (`%LOCALAPPDATA%\Microsoft\WindowsApps\`) are stubs, not installs.
fn is_store_alias(path: &Path) -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    let alias_dir = Path::new(&local).join(r"Microsoft\WindowsApps");
    let norm = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\");
    let dir = norm(&alias_dir);
    norm(path).starts_with(&format!("{}\\", dir.trim_end_matches('\\')))
}

/// A Command Prompt profile when `tool` resolves to a real (non-alias) executable.
fn cmd_profile_with_tool(tool: &str) -> Option<ShellProfile> {
    let Some(cmd) = profile_where(|p| p.kind == ShellKind::Cmd) else {
        skip("Command Prompt not found");
        return None;
    };
    match resolve_executable(&OsString::from(tool), &RealSystem) {
        Ok(path) if !is_store_alias(&path) => Some(cmd),
        Ok(_) => {
            skip(&format!("{tool} is only a Store alias"));
            None
        }
        Err(_) => {
            skip(&format!("{tool} not found"));
            None
        }
    }
}

/// `profile` without the history of whoever runs the tests.
fn without_history(profile: &ShellProfile) -> Program {
    let mut program = Program::new(profile.program.clone(), profile.args.clone());
    match profile.kind {
        ShellKind::PowerShell7 | ShellKind::WindowsPowerShell => {
            let quiet = ["-NoExit", "-Command", common::NO_HISTORY];
            program.args.extend(quiet.map(Into::into));
        }
        ShellKind::GitBash => program.env.push(("HISTFILE".into(), "/dev/null".into())),
        ShellKind::Cmd | ShellKind::Wsl => {}
    }
    program
}

/// Spawns `profile`, types `input`, waits up to `timeout_secs` for `expect` and asserts that
/// closing the session returns within `CLOSE_LIMIT`.
fn run_shell(profile: &ShellProfile, input: &str, expect: &Expect, timeout_secs: u64) {
    let (tx, _rx) = mpsc::channel();
    let spec = SessionSpec {
        program: without_history(profile),
        then: None,
        cwd: None,
        size: GridSize::new(120, 30),
        terminal: TerminalConfig::default(),
    };
    let session = Session::spawn(SessionId(1), spec, tx).expect("shell spawns");
    session
        .write(input.as_bytes().to_vec())
        .expect("input queued");
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let (found, screen) = loop {
        let screen = session.with_terminal(|t| t.screen_text());
        let found = expect.matches(&screen);
        if found || Instant::now() >= deadline {
            break (found, screen);
        }
        thread::sleep(Duration::from_millis(50));
    };
    let started = Instant::now();
    let _ = session.close();
    let closed_in = started.elapsed();
    assert!(
        closed_in <= CLOSE_LIMIT,
        "{}: close took {closed_in:?}",
        profile.name
    );
    assert!(
        found,
        "{}: expected output not found; screen:
{screen}",
        profile.name
    );
}

fn skip(why: &str) {
    eprintln!("SKIP: {why}");
}

#[test]
fn compat_cmd() {
    let Some(p) = profile_where(|p| p.kind == ShellKind::Cmd) else {
        return skip("Command Prompt not found");
    };
    run_shell(&p, "set /a 6*7\r", &Expect::Line("42"), S10);
}

#[test]
fn compat_windows_powershell() {
    let Some(p) = profile_where(|p| p.kind == ShellKind::WindowsPowerShell) else {
        return skip("Windows PowerShell not found");
    };
    run_shell(&p, "6*7\r", &Expect::Line("42"), S20);
}

#[test]
fn compat_pwsh() {
    let Some(p) = profile_where(|p| p.kind == ShellKind::PowerShell7) else {
        return skip("PowerShell 7 not found");
    };
    if is_store_alias(&p.program) {
        return skip("PowerShell 7 is only a Store alias");
    }
    run_shell(&p, "6*7\r", &Expect::Line("42"), S20);
}

#[test]
fn compat_git_bash() {
    let Some(p) = profile_where(|p| p.kind == ShellKind::GitBash) else {
        return skip("Git Bash not found");
    };
    run_shell(&p, "echo $((6*7))\r", &Expect::Line("42"), S20);
}

#[test]
fn compat_wsl() {
    let Some(p) = profile_where(|p| p.kind == ShellKind::Wsl) else {
        return skip("no WSL distribution found");
    };
    run_shell(&p, "echo $((6*7))\r", &Expect::Line("42"), S60);
}

#[test]
fn compat_unicode_powershell() {
    let Some(p) = profile_where(|p| p.kind == ShellKind::WindowsPowerShell) else {
        return skip("Windows PowerShell not found");
    };
    run_shell(
        &p,
        "[char]0x65E5 + [char]0x672C\r",
        &Expect::Line("日本"),
        S20,
    );
}

#[test]
fn compat_git_cli() {
    let Some(p) = cmd_profile_with_tool("git") else {
        return;
    };
    run_shell(
        &p,
        "git --version\r",
        &Expect::LineStart("git version"),
        S15,
    );
}

#[test]
fn compat_python_cli() {
    let Some(p) = cmd_profile_with_tool("python") else {
        return;
    };
    run_shell(&p, "python -c \"print(6*7)\"\r", &Expect::Line("42"), S15);
}

#[test]
fn compat_ssh_cli() {
    let Some(p) = cmd_profile_with_tool("ssh") else {
        return;
    };
    run_shell(&p, "ssh -V\r", &Expect::LineStart("OpenSSH"), S15);
}
