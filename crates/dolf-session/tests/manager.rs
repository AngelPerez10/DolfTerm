//! `SessionManager` against real `ConPTY` children: isolation, ids, reaping and parallel close.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::{HOLD_SCRIPT, cmd, powershell, spec, wait_any_exit, wait_screen};
use dolf_session::{
    CLOSE_GRACE, ExitStatus, SessionError, SessionEvent, SessionId, SessionManager,
};

#[test]
fn sessions_are_isolated() {
    let (tx, rx) = mpsc::channel();
    let mut m = SessionManager::new(tx);
    let ids: Vec<_> = (0..8)
        .map(|i| {
            m.spawn(spec(cmd(), &["/c", &format!("echo only-{i}")], 80, 24))
                .unwrap()
        })
        .collect();
    for _ in 0..8 {
        wait_any_exit(&rx, Duration::from_secs(20)).unwrap();
    }
    for (i, id) in ids.iter().enumerate() {
        let text = m.get(*id).unwrap().with_terminal(|t| t.screen_text());
        assert!(text.contains(&format!("only-{i}")));
        for j in (0..8).filter(|j| *j != i) {
            assert!(!text.contains(&format!("only-{j}")));
        }
    }
}

#[test]
fn ids_are_monotonic_and_never_reused() {
    let (tx, rx) = mpsc::channel();
    let mut m = SessionManager::new(tx);
    let a = m.spawn(spec(cmd(), &["/c", "exit 0"], 80, 24)).unwrap();
    wait_any_exit(&rx, Duration::from_secs(10)).unwrap();
    assert_eq!(m.reap(a), Some(ExitStatus::Exited(0)));
    let b = m.spawn(spec(cmd(), &["/c", "exit 0"], 80, 24)).unwrap();
    assert!(b > a);
    assert_eq!(m.get(a).map(|_| ()), None);
}

#[test]
fn reap_leaves_running_sessions_alone() {
    let (tx, _rx) = mpsc::channel();
    let mut m = SessionManager::new(tx);
    let id = m.spawn(spec(cmd(), &["/q", "/k"], 80, 24)).unwrap();
    assert_eq!(m.reap(id), None);
    assert_eq!(m.len(), 1);
    m.close_all();
    assert_eq!(m.len(), 0);
}

/// A manager holding 8 sessions whose children outlive `CTRL_CLOSE_EVENT`, so each close
/// takes `CLOSE_GRACE` and ends with the killer.
fn eight_stubborn_sessions() -> (SessionManager, mpsc::Receiver<SessionEvent>) {
    let (tx, rx) = mpsc::channel();
    let mut m = SessionManager::new(tx);
    let ids: Vec<_> = (0..8)
        .map(|_| {
            m.spawn(spec(
                powershell(),
                &["-NoProfile", "-Command", HOLD_SCRIPT],
                80,
                24,
            ))
            .unwrap()
        })
        .collect();
    for id in ids {
        assert!(wait_screen(
            m.get(id).unwrap(),
            |t| t.contains("hold-ready"),
            Duration::from_secs(60)
        ));
    }
    (m, rx)
}

/// Every one of the 8 sessions must have been killed after the grace period: otherwise the
/// timing would not prove that the closes overlapped (8 sequential closes take about 24 s).
fn assert_all_killed(rx: &mpsc::Receiver<SessionEvent>) {
    let statuses: Vec<_> = rx
        .try_iter()
        .filter_map(|e| match e {
            SessionEvent::Exited(_, status) => Some(status),
            _ => None,
        })
        .collect();
    assert_eq!(statuses, vec![ExitStatus::Killed; 8]);
}

#[test]
fn close_all_runs_in_parallel() {
    let (mut m, rx) = eight_stubborn_sessions();
    let t = Instant::now();
    m.close_all();
    let elapsed = t.elapsed();
    assert!(
        elapsed < Duration::from_secs(7),
        "close_all took {elapsed:?}"
    );
    assert!(
        elapsed + Duration::from_millis(100) >= CLOSE_GRACE,
        "close_all took {elapsed:?}"
    );
    assert_all_killed(&rx);
}

#[test]
fn dropping_the_manager_closes_in_parallel() {
    let (m, rx) = eight_stubborn_sessions();
    let t = Instant::now();
    drop(m);
    let elapsed = t.elapsed();
    assert!(elapsed < Duration::from_secs(7), "drop took {elapsed:?}");
    assert_all_killed(&rx);
}

#[test]
fn ids_start_at_one_and_are_listed_in_order() {
    let (tx, _rx) = mpsc::channel();
    let mut m = SessionManager::new(tx);
    let a = m.spawn(spec(cmd(), &["/q", "/k"], 80, 24)).unwrap();
    // A failed spawn still consumes its id.
    assert!(matches!(
        m.spawn(spec(cmd(), &["/q", "/k"], 0, 24)),
        Err(SessionError::Spawn(_))
    ));
    let b = m.spawn(spec(cmd(), &["/q", "/k"], 80, 24)).unwrap();
    assert_eq!((a, b), (SessionId(1), SessionId(3)));
    assert_eq!(m.ids(), vec![a, b]);
    assert!(matches!(
        m.close(a),
        Some(ExitStatus::Exited(_) | ExitStatus::Killed)
    ));
    assert_eq!(m.close(a), None);
    assert_eq!((m.ids(), m.len()), (vec![b], 1));
    m.close_all();
    assert_eq!((m.ids(), m.len(), m.is_empty()), (Vec::new(), 0, true));
}

#[test]
fn take_removes_without_closing() {
    let (tx, rx) = mpsc::channel();
    let mut m = SessionManager::new(tx);
    let a = m.spawn(spec(cmd(), &["/q", "/k"], 80, 24)).unwrap();
    let b = m.spawn(spec(cmd(), &["/q", "/k"], 80, 24)).unwrap();
    let taken = m.take(a).expect("a is held");
    assert!(m.take(a).is_none(), "a was already taken");
    assert_eq!(m.ids(), vec![b]);
    // Still running until the new owner closes it, here on another thread.
    assert!(
        taken
            .write(
                b"rem
"
                .to_vec()
            )
            .is_ok()
    );
    let closer = std::thread::spawn(move || taken.close());
    assert!(matches!(
        closer.join().unwrap(),
        ExitStatus::Exited(_) | ExitStatus::Killed
    ));
    let (exited, _) = wait_any_exit(&rx, Duration::from_secs(10)).unwrap();
    assert_eq!(exited, a);
    m.close_all();
}
