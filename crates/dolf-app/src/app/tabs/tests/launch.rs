//! Starting sessions off the UI thread.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use dolf_config::Config;
use dolf_session::Program;
use dolf_session::Session;
use dolf_session::SessionError;
use dolf_session::SessionEvent;
use dolf_session::SessionManager;
use dolf_session::SessionSpec;
use dolf_term::{ShellReport, TerminalConfig};

use super::{add_pane, grid, pane, three};
use crate::app::tabs::launch::{StartOutcome, start_outcome};
use crate::app::tabs::starter::{folder_name, shell_name, spawn_unlocked};
use crate::app::tabs::*;
use crate::shell;

#[test]
fn a_start_failure_is_fatal_only_for_the_only_tab() {
    let (mut tabs, [ta, tb, tc]) = three();
    let [a, b] = [ta, tb].map(|t| pane(&tabs, t));
    assert_eq!(start_outcome(&tabs, b, false, None), StartOutcome::CloseTab);
    let _ = tabs.close(tb);
    let _ = tabs.close(tc);
    // b was closed before its start failed: a, now alone, lives on.
    assert_eq!(start_outcome(&tabs, b, false, None), StartOutcome::Orphan);
    assert_eq!(start_outcome(&tabs, a, false, None), StartOutcome::Fatal);
    assert_eq!(
        start_outcome(&tabs, a, true, None),
        StartOutcome::CloseTab,
        "no failure to report while the window closes"
    );
}

#[test]
fn a_shell_that_ended_before_its_tab_attached_closes_the_tab() {
    let (mut tabs, [ta, tb, _]) = three();
    let [a, b] = [ta, tb].map(|t| pane(&tabs, t));
    assert_eq!(
        start_outcome(&tabs, a, false, Some(false)),
        StartOutcome::Attach
    );
    assert_eq!(
        start_outcome(&tabs, a, false, Some(true)),
        StartOutcome::CloseTab
    );
    let _ = tabs.close(tb);
    assert_eq!(
        start_outcome(&tabs, b, false, Some(false)),
        StartOutcome::Orphan
    );
    assert_eq!(
        start_outcome(&tabs, b, false, Some(true)),
        StartOutcome::Orphan
    );
}

#[test]
fn late_start_for_a_closed_pane_is_orphaned() {
    let (mut tabs, [a, ..]) = three();
    let kept = tabs.get(a).unwrap().focused_pane_id().unwrap();
    let gone = add_pane(&mut tabs, a);
    tabs.pane_mut(a, kept).unwrap().session = Some(SessionId(1));
    // The pane is closed before its shell started.
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    assert_eq!(term.remove(gone).map(|p| p.id), Some(gone));
    assert_eq!(term.focused, kept);
    for exited in [Some(false), Some(true), None] {
        assert_eq!(
            start_outcome(&tabs, gone, false, exited),
            StartOutcome::Orphan
        );
    }
    // The rest is untouched.
    assert_eq!(
        start_outcome(&tabs, kept, false, Some(false)),
        StartOutcome::Attach
    );
    assert_eq!(tabs.by_session(SessionId(1)), Some((a, kept)));
    assert_eq!(tabs.len(), 3);
}

/// The Command Prompt, through the same resolution as the tabs.
fn cmd_spec(args: &[&str]) -> SessionSpec {
    let config = Config {
        default_shell: Some("Command Prompt".into()),
        ..Config::default()
    };
    let program = shell::resolve(&config).unwrap().path;
    SessionSpec {
        program: Program::new(program, args.iter().map(std::ffi::OsString::from).collect()),
        then: None,
        cwd: None,
        size: grid(),
        terminal: TerminalConfig::default(),
    }
}

/// Waits up to 10 s for the `Exited` of `id`.
fn wait_exited(rx: &std::sync::mpsc::Receiver<SessionEvent>, id: SessionId) -> bool {
    let deadline = Instant::now() + std::time::Duration::from_secs(10);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(SessionEvent::Exited(i, _)) if i == id => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    false
}

#[test]
fn sessions_are_spawned_outside_the_sessions_lock() {
    let (tx, rx) = std::sync::mpsc::channel();
    let sessions = Mutex::new(Some(SessionManager::new(tx)));
    let id = spawn_unlocked(&sessions, |id, events| {
        // Deterministic: the UI thread could take the lock now, during the spawn.
        assert!(
            sessions.try_lock().is_ok(),
            "the lock is held during the spawn"
        );
        Session::spawn(id, cmd_spec(&["/c", "exit 0"]), events)
    })
    .unwrap();
    assert_eq!(lock(&sessions).as_ref().unwrap().ids(), vec![id]);
    assert!(wait_exited(&rx, id));
    lock(&sessions).take().unwrap().close_all();
}

#[test]
fn a_session_spawned_after_the_manager_is_gone_is_closed() {
    let (tx, rx) = std::sync::mpsc::channel();
    let sessions = Mutex::new(Some(SessionManager::new(tx)));
    let mut spawned = None;
    let result = spawn_unlocked(&sessions, |id, events| {
        spawned = Some(id);
        // The window's closer takes the manager while the spawn runs.
        let manager = lock(&sessions).take();
        assert!(manager.is_some());
        // A shell that runs until it is closed.
        Session::spawn(id, cmd_spec(&["/q", "/k"]), events)
    });
    assert!(matches!(result, Err(SessionError::Closed)), "{result:?}");
    assert!(
        wait_exited(&rx, spawned.unwrap()),
        "the orphan session was not closed"
    );
}

#[test]
fn launch_names_are_the_last_components() {
    assert_eq!(shell_name(Path::new(r"C:\Windows\System32\cmd.exe")), "cmd");
    assert_eq!(
        shell_name(Path::new(r"C:\Program Files\PowerShell\7\pwsh.exe")),
        "pwsh"
    );
    assert_eq!(folder_name(Some(Path::new(r"C:\Users\someone\dev"))), "dev");
    assert_eq!(folder_name(Some(Path::new(r"C:\"))), r"C:\");
    assert_ne!(folder_name(None), "");
}

/// The shell reaches its prompt before the pane has its session: that report is not lost, and
/// does not hold back the next ones.
#[test]
fn a_pane_catches_up_with_what_was_said_before_it_had_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let inner = dir.path().join("inner");
    std::fs::create_dir(&inner).unwrap();
    let config = Config {
        default_shell: Some("Command Prompt".into()),
        ..Config::default()
    };
    let (tx, events) = std::sync::mpsc::channel();
    let spec = SessionSpec {
        program: shell::resolve(&config).unwrap(),
        then: None,
        cwd: Some(inner.clone()),
        size: grid(),
        terminal: TerminalConfig::default(),
    };
    let session = Session::spawn(dolf_session::SessionId(1), spec, tx).unwrap();
    // Taken from the queue and given to nobody.
    let lose_one = || {
        let limit = Duration::from_secs(10);
        while !matches!(events.recv_timeout(limit).unwrap(), SessionEvent::Shell(_)) {}
    };
    lose_one();
    let mut pane = Pane::new(PaneId(1), grid());
    pane.catch_up(&session, Instant::now());
    assert_eq!(pane.cwd.as_deref(), Some(&*inner));
    assert_eq!(pane.folder, "inner");
    session.write(b"cd ..\r".to_vec()).unwrap();
    lose_one();
    pane.catch_up(&session, Instant::now());
    assert_eq!(pane.cwd.as_deref(), Some(dir.path()));
    let again = ShellReport {
        folder: Some(dir.path().into()),
        prompt: true,
    };
    assert!(!pane.on_shell(again), "it was there already");
    let _ = session.close();
}
