//! `SessionManager` against real `ConPTY` children: isolation, ids, reaping and parallel close.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::{HOLD_SCRIPT, cmd, powershell, spec, wait_any_exit, wait_screen};
use dolf_session::{
    CLOSE_GRACE, ExitStatus, Session, SessionError, SessionEvent, SessionId, SessionManager,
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
    assert!(taken.write(b"rem\r\n".to_vec()).is_ok());
    let closer = std::thread::spawn(move || taken.close());
    assert!(matches!(
        closer.join().unwrap(),
        ExitStatus::Exited(_) | ExitStatus::Killed
    ));
    let (exited, _) = wait_any_exit(&rx, Duration::from_secs(10)).unwrap();
    assert_eq!(exited, a);
    m.close_all();
}

#[test]
fn reserved_sessions_are_spawned_outside_and_inserted() {
    let (tx, rx) = mpsc::channel();
    let mut m = SessionManager::new(tx);
    let (a, events) = m.reserve();
    let (b, _) = m.reserve();
    assert!(b > a, "every reservation consumes an id");
    // Spawned without the manager, so a caller can do it with its lock released.
    let session = Session::spawn(a, spec(cmd(), &["/c", "exit 3"], 80, 24), events).unwrap();
    assert_eq!(m.insert(session).ok(), Some(a));
    assert_eq!(m.ids(), vec![a]);
    // Its events go to the manager's channel.
    assert_eq!(
        wait_any_exit(&rx, Duration::from_secs(10)),
        Some((a, ExitStatus::Exited(3)))
    );
    // An id already held is refused and the session handed back.
    let (c, events) = m.reserve();
    let twin = Session::spawn(a, spec(cmd(), &["/c", "exit 0"], 80, 24), events).unwrap();
    let back = m.insert(twin).expect_err("a is already held");
    assert_eq!(back.id(), a);
    let _ = back.close();
    assert!(m.spawn(spec(cmd(), &["/c", "exit 0"], 80, 24)).unwrap() > c);
    m.close_all();
}

#[test]
fn insert_refuses_ids_never_reserved() {
    let (tx, _rx) = mpsc::channel();
    let mut m = SessionManager::new(tx.clone());
    let (a, _) = m.reserve();
    // 0 is never handed out, and the next id has not been reserved yet.
    for id in [SessionId(0), SessionId(a.0 + 1), SessionId(u64::MAX)] {
        let session =
            Session::spawn(id, spec(cmd(), &["/c", "exit 0"], 80, 24), tx.clone()).unwrap();
        let back = m
            .insert(session)
            .expect_err("an id never reserved was taken");
        assert_eq!(back.id(), id);
        let _ = back.close();
    }
    assert!(m.is_empty());
    // The next spawn still gets the next id, which no refused session holds.
    assert_eq!(
        m.spawn(spec(cmd(), &["/c", "exit 0"], 80, 24)).unwrap(),
        SessionId(a.0 + 1)
    );
    m.close_all();
}
