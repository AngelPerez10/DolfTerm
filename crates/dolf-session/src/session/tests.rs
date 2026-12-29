use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dolf_term::{GridSize, TerminalConfig, TerminalEvent};

use super::{CLOSE_LIMIT, Program, Session, SessionSpec};
use crate::event::{ExitStatus, SessionEvent, SessionId};
use crate::threads::{Fault, INJECTED_PANIC as INJECTED};

/// Keeps the expected panic message of the injected panic out of the test output.
fn silence_injected_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if info.payload().downcast_ref::<&str>() != Some(&INJECTED) {
            default(info);
        }
    }));
}

/// An interactive `cmd.exe` that waits for input.
fn test_spec_interactive() -> SessionSpec {
    let root = std::env::var_os("SystemRoot").expect("SystemRoot is set");
    SessionSpec {
        program: Program::new(
            PathBuf::from(root).join(r"System32\cmd.exe"),
            vec!["/q".into(), "/k".into()],
        ),
        then: None,
        cwd: None,
        size: GridSize::new(80, 24),
        terminal: TerminalConfig::default(),
    }
}

/// Copy of `HOLD_SCRIPT` in `tests/common`: a PowerShell child whose console control handler
/// never returns, so it outlives `CTRL_CLOSE_EVENT`. Prints `hold-ready` once installed.
const HOLD_SCRIPT: &str = "Add-Type -TypeDefinition 'using System; using System.Threading; \
    using System.Runtime.InteropServices; public static class Hold { \
    public delegate bool Handler(uint t); static Handler keep = new Handler(Block); \
    static bool Block(uint t) { Thread.Sleep(Timeout.Infinite); return true; } \
    [DllImport(\"kernel32.dll\")] static extern bool SetConsoleCtrlHandler(Handler h, bool add); \
    public static void Install() { SetConsoleCtrlHandler(keep, true); } }'; \
    [Hold]::Install(); Write-Host hold-ready; Start-Sleep -Seconds 60";

/// Windows PowerShell running [`HOLD_SCRIPT`].
fn test_spec_hold() -> SessionSpec {
    let root = std::env::var_os("SystemRoot").expect("SystemRoot is set");
    SessionSpec {
        program: Program::new(
            PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
            vec!["-NoProfile".into(), "-Command".into(), HOLD_SCRIPT.into()],
        ),
        then: None,
        cwd: None,
        size: GridSize::new(80, 24),
        terminal: TerminalConfig::default(),
    }
}

/// Returns the first event matching `pred`, skipping the others.
fn recv_until(
    rx: &Receiver<SessionEvent>,
    pred: impl Fn(&SessionEvent) -> bool,
    timeout: Duration,
) -> Option<SessionEvent> {
    let deadline = Instant::now() + timeout;
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(ev) if pred(&ev) => return Some(ev),
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// Polls `pred` every 20 ms (acceptable only in tests) until it holds or `timeout` elapses.
fn wait_until(pred: impl Fn() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if pred() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_screen(s: &Session, pred: impl Fn(&str) -> bool, timeout: Duration) -> bool {
    wait_until(|| pred(&s.with_terminal(|t| t.screen_text())), timeout)
}

/// `close_until` honours the caller's join deadline: with one already past it does not wait
/// for the threads (nor for the child, which ignores `CTRL_CLOSE_EVENT` and would otherwise
/// only die after `CLOSE_GRACE`), goes straight to the fallback and kills the child.
#[test]
fn close_until_a_past_deadline_skips_the_join_wait() {
    let (tx, _rx) = mpsc::channel();
    let s = Session::spawn(SessionId(3), test_spec_hold(), tx).unwrap();
    assert!(wait_screen(
        &s,
        |t| t.contains("hold-ready"),
        Duration::from_secs(30)
    ));
    let process = s.running.process();
    let t = Instant::now();
    let status = s.close_until(Instant::now());
    let elapsed = t.elapsed();
    assert!(
        elapsed < Duration::from_millis(1_500),
        "close took {elapsed:?}"
    );
    assert_eq!(status, ExitStatus::Killed);
    assert!(matches!(
        process.wait(Some(Duration::from_secs(1))),
        Ok(Some(_))
    ));
}

#[test]
fn control_thread_panic_fails_only_that_session() {
    silence_injected_panics();
    let (tx, rx) = mpsc::channel();
    let bad = Session::spawn(SessionId(1), test_spec_interactive(), tx.clone()).unwrap();
    let good = Session::spawn(SessionId(2), test_spec_interactive(), tx).unwrap();
    bad.inject(Fault::Run);
    let ev = recv_until(
        &rx,
        |e| matches!(e, SessionEvent::Exited(SessionId(1), _)),
        Duration::from_secs(10),
    )
    .unwrap();
    assert!(
        matches!(&ev, SessionEvent::Exited(_, ExitStatus::Failed(m)) if m.contains(INJECTED)),
        "unexpected {ev:?}"
    );
    // Recovery closed the console and ended the child, so every thread of `bad` stops.
    assert!(wait_until(
        || bad.threads.iter().all(JoinHandle::is_finished),
        Duration::from_secs(10)
    ));
    assert!(matches!(
        bad.running.process().wait(Some(Duration::ZERO)),
        Ok(Some(_))
    ));
    good.write(b"set /a 40+2\r".to_vec()).unwrap();
    assert!(wait_screen(
        &good,
        |t| t.contains("42"),
        Duration::from_secs(10)
    ));
    drop(bad);
    good.close();
}

/// Exited events of session `id` among `events`.
fn exits(events: &[SessionEvent], id: SessionId) -> Vec<ExitStatus> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::Exited(sid, status) if *sid == id => Some(status.clone()),
            _ => None,
        })
        .collect()
}

/// Even when the recovery after a control panic and the hardening after it both panic, the
/// session finishes on its own (`Exited` exactly once) and closes within the limit.
#[test]
fn failed_recovery_still_emits_exited_once() {
    silence_injected_panics();
    let (tx, rx) = mpsc::channel();
    let s = Session::spawn(SessionId(4), test_spec_interactive(), tx).unwrap();
    s.inject(Fault::Hardening);
    let ev = recv_until(
        &rx,
        |e| matches!(e, SessionEvent::Exited(SessionId(4), _)),
        Duration::from_secs(10),
    );
    assert!(
        matches!(&ev, Some(SessionEvent::Exited(_, ExitStatus::Failed(m))) if m.contains(INJECTED)),
        "unexpected {ev:?}"
    );
    let t = Instant::now();
    assert!(matches!(s.close(), ExitStatus::Failed(_)));
    assert!(t.elapsed() <= CLOSE_LIMIT, "close took {:?}", t.elapsed());
    assert_eq!(exits(&rx.try_iter().collect::<Vec<_>>(), SessionId(4)), []);
}

/// If every thread ends without the session being finished, `close` still emits `Exited`
/// exactly once, with the status it returns.
#[test]
fn close_emits_exited_when_the_threads_ended_without_finishing() {
    let (tx, rx) = mpsc::channel();
    let s = Session::spawn(SessionId(5), test_spec_interactive(), tx).unwrap();
    s.inject(Fault::LostFinish);
    assert!(wait_until(
        || s.threads.iter().all(JoinHandle::is_finished),
        Duration::from_secs(10)
    ));
    let status = s.close();
    assert!(matches!(status, ExitStatus::Failed(_)), "{status:?}");
    assert_eq!(
        exits(&rx.try_iter().collect::<Vec<_>>(), SessionId(5)),
        [status]
    );
}

#[test]
fn reading_the_terminal_leaves_its_events_pending() {
    let (tx, rx) = mpsc::channel();
    let s = Session::spawn(SessionId(1), test_spec_interactive(), tx).unwrap();
    assert!(wait_screen(
        &s,
        |t| t.contains('>'),
        Duration::from_secs(10)
    ));
    // From the prompt on, only this test makes events.
    let tell = || {
        s.shared.wake();
        s.shared.publish(vec![TerminalEvent::Bell]);
        s.shared
            .publish(vec![TerminalEvent::TitleChanged("title".into())]);
    };
    tell();
    let _ = rx.try_iter().count();
    assert!(s.read_terminal(|t| t.screen_text().contains('>')));
    tell();
    let sent: Vec<SessionEvent> = rx.try_iter().collect();
    assert!(sent.is_empty(), "the reader acknowledged them: {sent:?}");
    // The consumer of the events does.
    s.with_terminal(|_| ());
    tell();
    assert_eq!(rx.try_iter().count(), 3);
    let _ = s.close();
}

/// Whoever closes an expired synchronized update says that there is something to draw. Reading
/// the keyboard modes, as each key does, also closes it, and draws nothing.
#[test]
fn an_update_that_expired_is_announced_whoever_closes_it() {
    let (tx, rx) = mpsc::channel();
    let s = Session::spawn(SessionId(4), test_spec_interactive(), tx).unwrap();
    assert!(wait_screen(
        &s,
        |t| t.contains('>'),
        Duration::from_secs(10)
    ));
    // Not from the child: the control thread knows nothing of it, so it cannot close it first.
    s.shared.terminal().advance(b"\x1b[?2026hheld back");
    thread::sleep(Duration::from_millis(200));
    s.with_terminal(|_| ());
    while rx.try_recv().is_ok() {}
    s.shared.terminal().advance(b"\x1b[?2026hheld again");
    thread::sleep(Duration::from_millis(200));
    s.with_terminal(|t| t.input_modes());
    let output = |e: &SessionEvent| matches!(e, SessionEvent::Output(_));
    assert!(recv_until(&rx, output, Duration::from_secs(2)).is_some());
    assert!(s.read_terminal(|t| t.screen_text().contains("held again")));
}

/// More sizes than messages fit, while the control thread is busy: the last one is applied.
#[test]
fn the_last_size_is_never_lost() {
    let (tx, _rx) = mpsc::channel();
    let s = Session::spawn(SessionId(5), test_spec_interactive(), tx).unwrap();
    let busy = s.shared.terminal();
    for cols in 0..600 {
        s.resize(GridSize::new(80 + cols % 50, 24)).unwrap();
    }
    s.resize(GridSize::new(77, 21)).unwrap();
    drop(busy);
    let resized = || s.read_terminal(|t| t.size() == GridSize::new(77, 21));
    assert!(wait_until(resized, Duration::from_secs(10)));
}
