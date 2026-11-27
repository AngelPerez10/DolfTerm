//! OSC 9;4 progress through a real `ConPTY`: does conhost pass it through to the terminal?

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use common::{powershell, spec};
use dolf_session::{ExitStatus, Session, SessionEvent, SessionId};
use dolf_term::Progress;

/// Waits up to `timeout` for a `Progress` event of `id`.
fn wait_progress(
    rx: &Receiver<SessionEvent>,
    id: SessionId,
    timeout: Duration,
) -> Option<Progress> {
    let deadline = Instant::now() + timeout;
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(SessionEvent::Progress(sid, p)) if sid == id => return Some(p),
            Ok(SessionEvent::Exited(sid, _)) if sid == id => return None,
            Ok(_) => {}
            Err(_) => return None,
        }
    }
}

/// Runs `script` in PowerShell and returns the first progress it reports within 5 s.
fn progress_of(id: SessionId, script: &str) -> Option<Progress> {
    let (tx, rx) = mpsc::channel();
    let session = Session::spawn(
        id,
        spec(powershell(), &["-NoProfile", "-Command", script], 80, 24),
        tx,
    )
    .unwrap();
    let start = Instant::now();
    let got = wait_progress(&rx, id, Duration::from_secs(5));
    if got.is_some() {
        assert!(start.elapsed() <= Duration::from_secs(5));
        assert_eq!(session.take_progress().map(|r| r.last), got);
    }
    let status = session.close();
    assert!(matches!(status, ExitStatus::Exited(_) | ExitStatus::Killed));
    got
}

#[test]
fn osc_9_4_crosses_conpty() {
    let script = "[Console]::Write([char]27 + ']9;4;3' + [char]7); Start-Sleep -Seconds 10";
    assert_eq!(
        progress_of(SessionId(40), script),
        Some(Progress::Indeterminate)
    );
}

#[test]
fn osc_9_4_with_st_crosses_conpty() {
    let script =
        "[Console]::Write([char]27 + ']9;4;1;42' + [char]27 + [char]92); Start-Sleep -Seconds 10";
    assert_eq!(
        progress_of(SessionId(41), script),
        Some(Progress::Normal(42))
    );
}
