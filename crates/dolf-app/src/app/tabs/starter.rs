//! Starting a session on a thread of its own, so the UI never waits for it.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;

use dolf_config::Config;
use dolf_platform::RealSystem;
use dolf_session::{Session, SessionError, SessionEvent, SessionId, SessionManager, SessionSpec};
use dolf_term::{GridSize, TerminalConfig};
use dolf_ui::PaneId;
use dolf_window::Waker;

use crate::agent_cli::{self, AgentStart};
use crate::app::{Fatal, Shared, StartError, lock, thread_error};
use crate::shell;

/// What a starter thread delivers for its tab.
#[derive(Debug)]
pub(crate) struct Launched {
    pub(crate) session: SessionId,
    pub(crate) shell_name: String,
    pub(crate) folder: String,
    /// The folder the shell started in (`None`: it inherited the app's).
    pub(crate) cwd: Option<PathBuf>,
}

/// The program name of `program` without directory or extension (`cmd` for `cmd.exe`).
pub(super) fn shell_name(program: &Path) -> String {
    program
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

/// The last component of the starting folder (`cwd`, or the app's own when the shell
/// inherits it); a drive root is shown whole.
pub(super) fn folder_name(cwd: Option<&Path>) -> String {
    let own;
    let dir = match cwd {
        Some(dir) => dir,
        None => match std::env::current_dir() {
            Ok(dir) => {
                own = dir;
                own.as_path()
            }
            Err(_) => return String::new(),
        },
    };
    match dir.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => dir.to_string_lossy().into_owned(),
    }
}

/// What a pane's session starts with.
#[derive(Debug, Default)]
pub(crate) struct Start {
    /// The folder. If it is not usable any more, the shell goes to the configured one or to the
    /// profile; an agent does not start.
    pub(crate) cwd: Option<PathBuf>,
    /// The agent that has the terminal until it ends; then the shell does.
    pub(crate) agent: Option<AgentStart>,
    pub(crate) supply_status: bool,
}

/// Resolves the shell (S19: the same `shell::resolve` for every tab) and spawns its session
/// in the shared manager, after the agent of `start` if there is one. An agent is started where
/// and as the user saw it, or not at all: what it was asked to do in one folder would do harm in
/// another. `SessionError::Closed` once the window's closer took the manager.
fn start_session(
    shared: &Shared,
    config: &Config,
    grid: GridSize,
    terminal: TerminalConfig,
    start: &Start,
) -> Result<Launched, StartError> {
    let shell = shell::resolve(config)?;
    let shell_name = shell_name(&shell.path);
    let (program, then, cwd) = match &start.agent {
        None => (
            shell,
            None,
            shell::launch_directory(start.cwd.as_deref(), config),
        ),
        Some(agent) => {
            let folder = start.cwd.clone().filter(|dir| shell::usable(dir));
            let folder = folder.ok_or(StartError::AgentFolder)?;
            let mut program = agent_cli::command(agent, &RealSystem).ok_or(StartError::NoAgent)?;
            if start.supply_status && agent.agent == "claude" {
                crate::claude_status::supply(&mut program, &folder);
            }
            (program, Some(shell), Some(folder))
        }
    };
    let folder = folder_name(cwd.as_deref());
    let spec = SessionSpec {
        program,
        then,
        cwd: cwd.clone(),
        size: grid,
        terminal,
    };
    let session = spawn_unlocked(&shared.sessions, |id, events| {
        Session::spawn(id, spec, events)
    })?;
    Ok(Launched {
        session,
        shell_name,
        folder,
        cwd,
    })
}

/// Spawns a session for the manager in `sessions` with `spawn`, which runs with the lock
/// released: the spawn (`CreatePseudoConsole`, `CreateProcessW`) can take any time, and the UI
/// thread takes the lock for every session call. The id is reserved and the session inserted
/// under the lock. When the manager is gone by then (the window's closer took it), the session
/// is closed here, on the starter thread, which `Shared::shutdown` joins.
pub(super) fn spawn_unlocked(
    sessions: &Mutex<Option<SessionManager>>,
    spawn: impl FnOnce(SessionId, Sender<SessionEvent>) -> Result<Session, SessionError>,
) -> Result<SessionId, SessionError> {
    let (id, events) = lock(sessions)
        .as_mut()
        .ok_or(SessionError::Closed)?
        .reserve();
    let session = spawn(id, events)?;
    let refused = match lock(sessions).as_mut() {
        Some(manager) => match manager.insert(session) {
            Ok(id) => return Ok(id),
            Err(session) => *session,
        },
        None => session,
    };
    // Closed with the lock released (it takes up to `CLOSE_LIMIT`).
    let _ = refused.close();
    Err(SessionError::Closed)
}

/// Starts the session of the pane `pane` with `start` on a `dolf-start` thread, which queues the
/// result in [`Shared::started`] and wakes the UI.
pub(crate) fn spawn_starter(
    shared: &Arc<Shared>,
    waker: &Waker,
    config: &Config,
    terminal: TerminalConfig,
    pane: PaneId,
    grid: GridSize,
    start: Start,
) -> Result<(), Fatal> {
    let shared_ = Arc::clone(shared);
    let waker = waker.clone();
    let config = config.clone();
    let starter = thread::Builder::new()
        .name("dolf-start".into())
        .spawn(move || {
            let result = start_session(&shared_, &config, grid, terminal, &start);
            lock(&shared_.started).push_back((pane, result));
            waker.wake();
        })
        .map_err(|e| thread_error(&e))?;
    shared.keep(starter);
    Ok(())
}
