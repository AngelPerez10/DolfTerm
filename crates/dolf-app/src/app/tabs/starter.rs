//! Starting a session on a thread of its own, so the UI never waits for it.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;

use dolf_config::Config;
use dolf_session::{Session, SessionError, SessionEvent, SessionId, SessionManager, SessionSpec};
use dolf_term::{GridSize, TerminalConfig};
use dolf_ui::PaneId;
use dolf_window::Waker;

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

/// Resolves the shell (S19: the same `shell::resolve` for every tab) and spawns its session
/// in the shared manager, in `cwd` (the folder chosen in New session) when it is still a usable
/// directory, else in the configured starting directory or the profile. `SessionError::Closed`
/// once the window's closer took the manager.
fn start_session(
    shared: &Shared,
    config: &Config,
    grid: GridSize,
    terminal: TerminalConfig,
    cwd: Option<&Path>,
) -> Result<Launched, StartError> {
    let program = shell::resolve(config)?;
    let cwd = shell::launch_directory(cwd, config);
    let shell_name = shell_name(&program.path);
    let folder = folder_name(cwd.as_deref());
    let spec = SessionSpec {
        program,
        then: None,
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

/// Starts the shell of the pane `pane` on a `dolf-start` thread, in `cwd` if given (see
/// [`start_session`]), which queues the result in [`Shared::started`] and wakes the UI.
pub(crate) fn spawn_starter(
    shared: &Arc<Shared>,
    waker: &Waker,
    config: &Config,
    terminal: TerminalConfig,
    pane: PaneId,
    grid: GridSize,
    cwd: Option<PathBuf>,
) -> Result<(), Fatal> {
    let shared_ = Arc::clone(shared);
    let waker = waker.clone();
    let config = config.clone();
    let starter = thread::Builder::new()
        .name("dolf-start".into())
        .spawn(move || {
            let result = start_session(&shared_, &config, grid, terminal, cwd.as_deref());
            lock(&shared_.started).push_back((pane, result));
            waker.wake();
        })
        .map_err(|e| thread_error(&e))?;
    shared.keep(starter);
    Ok(())
}
