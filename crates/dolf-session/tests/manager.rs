//! `SessionManager` against real `ConPTY` children: isolation, ids, reaping and parallel close.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::{cmd, spec, wait_any_exit};
use dolf_session::{ExitStatus, SessionError, SessionId, SessionManager};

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

#[test]
fn close_all_runs_in_parallel() {
    let (tx, _rx) = mpsc::channel();
    let mut m = SessionManager::new(tx);
    for _ in 0..8 {
        m.spawn(spec(
            cmd(),
            &["/c", "for /l %i in (0,0,1) do @ping -n 2 127.0.0.1 >nul"],
            80,
            24,
        ))
        .unwrap();
    }
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    m.close_all();
    assert!(
        t.elapsed() < Duration::from_secs(7),
        "close_all took {:?}",
        t.elapsed()
    );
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
