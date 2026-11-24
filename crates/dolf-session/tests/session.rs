//! Session lifecycle against real `ConPTY` children: output, input, resize, events and shutdown.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::{cmd, powershell, process_is_alive, spec, wait_exit, wait_screen};
use dolf_session::{
    CLOSE_GRACE, CLOSE_LIMIT, ExitStatus, Session, SessionError, SessionEvent, SessionId,
    SessionState,
};
use dolf_term::GridSize;

#[test]
fn runs_command_and_reports_exit() {
    let (tx, rx) = mpsc::channel();
    let s = Session::spawn(
        SessionId(1),
        spec(cmd(), &["/c", "echo session-marker"], 80, 24),
        tx,
    )
    .unwrap();
    assert_eq!(
        wait_exit(&rx, SessionId(1), Duration::from_secs(10)).map(|(s, _)| s),
        Some(ExitStatus::Exited(0))
    );
    assert!(
        s.with_terminal(|t| t.screen_text())
            .contains("session-marker")
    );
    assert_eq!(s.state(), SessionState::Exited(ExitStatus::Exited(0)));
    assert_eq!(s.close(), ExitStatus::Exited(0));
}

#[test]
fn exit_code_is_propagated() {
    let (tx, rx) = mpsc::channel();
    let _s = Session::spawn(SessionId(2), spec(cmd(), &["/c", "exit 3"], 80, 24), tx).unwrap();
    assert_eq!(
        wait_exit(&rx, SessionId(2), Duration::from_secs(10)).map(|(s, _)| s),
        Some(ExitStatus::Exited(3))
    );
}

#[test]
fn interactive_input_and_resize() {
    let (tx, _rx) = mpsc::channel();
    let s = Session::spawn(SessionId(3), spec(cmd(), &["/q", "/k"], 100, 30), tx).unwrap();
    s.write(b"set /a 40+2\r".to_vec()).unwrap();
    assert!(wait_screen(
        &s,
        |t| t.contains("42"),
        Duration::from_secs(10)
    ));
    s.resize(GridSize::new(133, 40)).unwrap();
    s.write(b"mode con\r".to_vec()).unwrap();
    assert!(wait_screen(
        &s,
        |t| t.contains("133"),
        Duration::from_secs(10)
    ));
    assert!(matches!(
        s.close(),
        ExitStatus::Exited(_) | ExitStatus::Killed
    ));
}

#[test]
fn session_environment_is_set() {
    let (tx, rx) = mpsc::channel();
    let s = Session::spawn(
        SessionId(7),
        spec(
            cmd(),
            &["/c", "echo %TERM_PROGRAM%-%DOLFTERM_SESSION%-%COLORTERM%"],
            80,
            24,
        ),
        tx,
    )
    .unwrap();
    wait_exit(&rx, SessionId(7), Duration::from_secs(10)).unwrap();
    assert!(
        s.with_terminal(|t| t.screen_text())
            .contains("DolfTerm-7-truecolor")
    );
}

// Review Focus #1
#[test]
fn close_is_bounded_for_unresponsive_child() {
    let (tx, _rx) = mpsc::channel();
    let s = Session::spawn(
        SessionId(4),
        spec(
            cmd(),
            &["/c", "for /l %i in (0,0,1) do @ping -n 2 127.0.0.1 >nul"],
            80,
            24,
        ),
        tx,
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let pid = s.pid();
    let t = Instant::now();
    let status = s.close();
    assert!(t.elapsed() <= CLOSE_LIMIT, "close took {:?}", t.elapsed());
    assert!(matches!(status, ExitStatus::Exited(_) | ExitStatus::Killed));
    assert!(!process_is_alive(pid));
}

// Review Focus #3
#[test]
fn output_wakeups_are_coalesced_under_flood() {
    let (tx, rx) = mpsc::channel();
    let s = Session::spawn(
        SessionId(5),
        spec(
            cmd(),
            &["/c", "for /l %i in (0,0,1) do @echo flood"],
            80,
            24,
        ),
        tx,
    )
    .unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let outputs = rx
        .try_iter()
        .filter(|e| matches!(e, SessionEvent::Output(_)))
        .count();
    assert_eq!(
        outputs, 1,
        "expected one pending wakeup without consumer reads"
    );
    s.with_terminal(|_| ());
    std::thread::sleep(Duration::from_millis(300));
    assert!(rx.try_iter().any(|e| matches!(e, SessionEvent::Output(_))));
    s.close();
}

#[test]
fn title_and_bell_events_are_forwarded() {
    let (tx, rx) = mpsc::channel();
    let _s = Session::spawn(
        SessionId(6),
        spec(
            powershell(),
            &[
                "-NoProfile",
                "-Command",
                "[Console]::Write([char]27 + ']0;dolf-title' + [char]7 + [char]7)",
            ],
            80,
            24,
        ),
        tx,
    )
    .unwrap();
    let (_, events) = wait_exit(&rx, SessionId(6), Duration::from_secs(15)).unwrap();
    assert!(
        events.contains(&SessionEvent::TitleChanged(
            SessionId(6),
            "dolf-title".into()
        )),
        "no title event in {events:?}"
    );
    assert!(
        events.contains(&SessionEvent::Bell(SessionId(6))),
        "no bell in {events:?}"
    );
}

#[test]
fn input_after_exit_is_rejected() {
    let (tx, rx) = mpsc::channel();
    let s = Session::spawn(SessionId(8), spec(cmd(), &["/c", "exit 0"], 80, 24), tx).unwrap();
    wait_exit(&rx, SessionId(8), Duration::from_secs(10)).unwrap();
    assert!(matches!(s.write(b"x".to_vec()), Err(SessionError::Closed)));
    s.begin_close();
    s.begin_close();
    assert_eq!(s.close(), ExitStatus::Exited(0));
}

/// A child whose console control handler never returns (so it outlives `CTRL_CLOSE_EVENT`)
/// must be terminated after `CLOSE_GRACE` and reported as `Killed`, within `CLOSE_LIMIT`.
#[test]
fn child_ignoring_ctrl_close_is_killed_after_grace() {
    const SCRIPT: &str = "Add-Type -TypeDefinition 'using System; using System.Threading; \
        using System.Runtime.InteropServices; public static class Hold { \
        public delegate bool Handler(uint t); static Handler keep = new Handler(Block); \
        static bool Block(uint t) { Thread.Sleep(Timeout.Infinite); return true; } \
        [DllImport(\"kernel32.dll\")] static extern bool SetConsoleCtrlHandler(Handler h, bool add); \
        public static void Install() { SetConsoleCtrlHandler(keep, true); } }'; \
        [Hold]::Install(); Write-Host hold-ready; Start-Sleep -Seconds 60";
    let (tx, _rx) = mpsc::channel();
    let s = Session::spawn(
        SessionId(9),
        spec(powershell(), &["-NoProfile", "-Command", SCRIPT], 80, 24),
        tx,
    )
    .unwrap();
    assert!(wait_screen(
        &s,
        |t| t.contains("hold-ready"),
        Duration::from_secs(30)
    ));
    let pid = s.pid();
    let t = Instant::now();
    let status = s.close();
    let elapsed = t.elapsed();
    // Killed by the session's own killer shortly after the grace period, not by a fallback.
    assert!(
        elapsed + Duration::from_millis(100) >= CLOSE_GRACE
            && elapsed < CLOSE_GRACE + Duration::from_secs(1),
        "close took {elapsed:?}"
    );
    assert!(elapsed <= CLOSE_LIMIT);
    assert_eq!(status, ExitStatus::Killed);
    assert!(!process_is_alive(pid));
}

/// A `Session` can be shared with (and moved to) other threads, e.g. inside an `Arc`.
#[test]
fn session_is_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Session>();
}
