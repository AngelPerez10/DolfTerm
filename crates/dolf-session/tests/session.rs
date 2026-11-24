//! Session lifecycle against real `ConPTY` children: output, input, resize, events and shutdown.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::{HOLD_SCRIPT, cmd, powershell, process_is_alive, spec, wait_exit, wait_screen};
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

// Review Focus #1 and #3: a close while the child floods output must stay bounded. The flood
// carries `ESC [ c` (DA1) queries for the response path; current Windows 11 conhost answers
// them itself instead of forwarding them, but should a build forward them, this flood also
// drives the reader's PTY responses.
#[test]
fn close_is_bounded_under_flood_with_queries() {
    let (tx, _rx) = mpsc::channel();
    let s = Session::spawn(
        SessionId(11),
        spec(
            cmd(),
            &["/c", "for /l %i in (0,0,1) do @echo \x1b[cflood"],
            80,
            24,
        ),
        tx,
    )
    .unwrap();
    assert!(wait_screen(
        &s,
        |t| t.contains("flood"),
        Duration::from_secs(10)
    ));
    let pid = s.pid();
    let t = Instant::now();
    let status = s.close();
    let elapsed = t.elapsed();
    assert!(elapsed <= CLOSE_LIMIT, "close took {elapsed:?}");
    // `cmd` honours `CTRL_CLOSE_EVENT`, so the normal sequence (the reader drains while the
    // console closes) must finish it: the join fallback would only end it after `JOIN_BUDGET`.
    assert!(elapsed < CLOSE_GRACE, "close took {elapsed:?}");
    assert!(
        matches!(status, ExitStatus::Exited(_) | ExitStatus::Killed),
        "{status:?}"
    );
    assert!(!process_is_alive(pid));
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
    let (tx, _rx) = mpsc::channel();
    let s = Session::spawn(
        SessionId(9),
        spec(
            powershell(),
            &["-NoProfile", "-Command", HOLD_SCRIPT],
            80,
            24,
        ),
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

#[test]
fn spawn_and_resize_reject_sizes_outside_limits() {
    let (tx, _rx) = mpsc::channel();
    for (cols, rows) in [
        (0, 24),
        (80, 0),
        (dolf_term::MAX_COLS + 1, 24),
        (80, dolf_term::MAX_ROWS + 1),
    ] {
        let r = Session::spawn(SessionId(1), spec(cmd(), &[], cols, rows), tx.clone());
        assert!(matches!(r, Err(SessionError::Spawn(_))), "{cols}x{rows}");
    }
    let s = Session::spawn(SessionId(2), spec(cmd(), &[], 80, 24), tx).unwrap();
    for (cols, rows) in [
        (0, 24),
        (dolf_term::MAX_COLS + 1, 24),
        (80, dolf_term::MAX_ROWS + 1),
    ] {
        assert!(matches!(
            s.resize(GridSize::new(cols, rows)),
            Err(SessionError::Spawn(_))
        ));
    }
    assert!(
        s.resize(GridSize::new(dolf_term::MAX_COLS, dolf_term::MAX_ROWS))
            .is_ok()
    );
    let _ = s.close();
}

fn is_title(e: &SessionEvent) -> bool {
    matches!(
        e,
        SessionEvent::TitleChanged(..) | SessionEvent::TitleReset(_)
    )
}

/// Counts of `(Output, Bell, title, ClipboardStore)` events in `events`.
fn kinds(events: &[SessionEvent]) -> (usize, usize, usize, usize) {
    let count = |pred: &dyn Fn(&SessionEvent) -> bool| events.iter().filter(|e| pred(e)).count();
    (
        count(&|e| matches!(e, SessionEvent::Output(_))),
        count(&|e| matches!(e, SessionEvent::Bell(_))),
        count(&is_title),
        count(&|e| matches!(e, SessionEvent::ClipboardStore(_))),
    )
}

/// Receives events until each kind counted by [`kinds`] has arrived at least `min` times
/// (component-wise); panics with what was seen after `timeout`.
fn recv_kinds(
    rx: &mpsc::Receiver<SessionEvent>,
    min: (usize, usize, usize, usize),
    timeout: Duration,
) -> Vec<SessionEvent> {
    let deadline = Instant::now() + timeout;
    let mut seen = Vec::new();
    loop {
        let have = kinds(&seen);
        if have.0 >= min.0 && have.1 >= min.1 && have.2 >= min.2 && have.3 >= min.3 {
            return seen;
        }
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(ev) => seen.push(ev),
            Err(err) => panic!("{err}; saw {have:?}"),
        }
    }
}

/// Number `n` of a `dolf-<n>` title, 0 for any other title.
fn title_number(title: Option<&str>) -> u64 {
    title
        .and_then(|t| t.strip_prefix("dolf-"))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

// Review Focus #3: BEL, OSC 0 and OSC 52 floods must not grow the event channel.
#[test]
fn bell_title_and_clipboard_events_are_coalesced_under_flood() {
    // Each iteration rings twice, sets the title `dolf-<i>` and copies "last" ("bGFzdA==").
    let script = "$e = [char]27; $b = [char]7; $i = 0; \
        $end = (Get-Date).AddSeconds(30); \
        while ((Get-Date) -lt $end) { $i++; \
        [Console]::Write($e + ']0;dolf-' + $i + $b + $b + $e + ']52;c;bGFzdA==' + $b) }";
    let (tx, rx) = mpsc::channel();
    let session = Session::spawn(
        SessionId(10),
        spec(powershell(), &["-NoProfile", "-Command", script], 80, 24),
        tx,
    )
    .unwrap();
    // The loop runs once the first bell arrives; from then on the consumer reads nothing.
    let mut seen = recv_kinds(&rx, (0, 1, 0, 0), Duration::from_secs(30));
    std::thread::sleep(Duration::from_secs(1));
    seen.extend(rx.try_iter());
    assert_eq!(kinds(&seen), (1, 1, 1, 1), "one pending event per kind");
    let sent = seen
        .iter()
        .find_map(|e| match e {
            SessionEvent::TitleChanged(_, title) => Some(title_number(Some(title))),
            SessionEvent::TitleReset(_) => Some(0),
            _ => None,
        })
        .unwrap();

    // Acknowledge: the current title (newer than the one sent) and the latest copy are readable.
    let current = session.with_terminal(|t| title_number(t.title()));
    assert!(current > sent, "title {current} not newer than {sent}");
    assert_eq!(session.take_clipboard().as_deref(), Some("last"));
    assert_eq!(session.take_clipboard(), None);
    // Each kind flows again, once.
    let again = recv_kinds(&rx, (1, 1, 1, 1), Duration::from_secs(10));
    assert_eq!(kinds(&again), (1, 1, 1, 1));

    let pid = session.pid();
    let start = Instant::now();
    let status = session.close();
    assert!(
        start.elapsed() <= CLOSE_LIMIT,
        "close took {:?}",
        start.elapsed()
    );
    assert!(matches!(status, ExitStatus::Exited(_) | ExitStatus::Killed));
    assert!(!process_is_alive(pid));
}
