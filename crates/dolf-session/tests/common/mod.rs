#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use dolf_session::{ExitStatus, Program, Session, SessionEvent, SessionId, SessionSpec};
use dolf_term::{GridSize, TerminalConfig};

fn system32() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot is set")).join("System32")
}

/// Absolute path of `cmd.exe`.
pub(crate) fn cmd() -> PathBuf {
    system32().join("cmd.exe")
}

/// Absolute path of Windows PowerShell 5.1, built from `%SystemRoot%`.
pub(crate) fn powershell() -> PathBuf {
    system32().join(r"WindowsPowerShell\v1.0\powershell.exe")
}

/// For a PowerShell the test types into: what it types must not go to the history of whoever runs
/// the tests.
pub(crate) const NO_HISTORY: &str = "Set-PSReadLineOption -HistorySaveStyle SaveNothing";

/// PowerShell script whose console control handler never returns, so the child outlives
/// `CTRL_CLOSE_EVENT` and has to be terminated after `CLOSE_GRACE`. Prints `hold-ready` once
/// the handler is installed.
pub(crate) const HOLD_SCRIPT: &str = "Add-Type -TypeDefinition 'using System; using System.Threading; \
    using System.Runtime.InteropServices; public static class Hold { \
    public delegate bool Handler(uint t); static Handler keep = new Handler(Block); \
    static bool Block(uint t) { Thread.Sleep(Timeout.Infinite); return true; } \
    [DllImport(\"kernel32.dll\")] static extern bool SetConsoleCtrlHandler(Handler h, bool add); \
    public static void Install() { SetConsoleCtrlHandler(keep, true); } }'; \
    [Hold]::Install(); Write-Host hold-ready; Start-Sleep -Seconds 60";

pub(crate) fn program_with(path: PathBuf, args: &[&str]) -> Program {
    Program::new(path, args.iter().map(OsString::from).collect())
}

pub(crate) fn spec(program: PathBuf, args: &[&str], cols: u16, rows: u16) -> SessionSpec {
    SessionSpec {
        program: program_with(program, args),
        then: None,
        cwd: None,
        size: GridSize::new(cols, rows),
        terminal: TerminalConfig::default(),
    }
}

/// Polls the visible screen every 20 ms (acceptable only in tests) until `pred` holds.
pub(crate) fn wait_screen(s: &Session, pred: impl Fn(&str) -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if pred(&s.with_terminal(|t| t.screen_text())) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Waits for `SessionEvent::Exited` of `id`; returns its status and every event seen until then.
pub(crate) fn wait_exit(
    rx: &Receiver<SessionEvent>,
    id: SessionId,
    timeout: Duration,
) -> Option<(ExitStatus, Vec<SessionEvent>)> {
    let deadline = Instant::now() + timeout;
    let mut seen = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(remaining) {
            Ok(SessionEvent::Exited(sid, status)) if sid == id => {
                seen.push(SessionEvent::Exited(sid, status.clone()));
                return Some((status, seen));
            }
            Ok(ev) => seen.push(ev),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// Whether a process with `pid` exists, via `tasklist` (this crate forbids `unsafe`).
pub(crate) fn process_is_alive(pid: u32) -> bool {
    let out = Command::new(system32().join("tasklist.exe"))
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist runs");
    assert!(out.status.success(), "tasklist failed");
    let needle = format!("\"{pid}\"");
    String::from_utf8_lossy(&out.stdout).contains(&needle)
}

/// Waits for the next `SessionEvent::Exited` of any session; returns its id and status.
pub(crate) fn wait_any_exit(
    rx: &Receiver<SessionEvent>,
    timeout: Duration,
) -> Option<(SessionId, ExitStatus)> {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(remaining) {
            Ok(SessionEvent::Exited(id, status)) => return Some((id, status)),
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
        }
    }
}
