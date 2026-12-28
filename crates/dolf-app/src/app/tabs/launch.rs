//! Starting a session without blocking the UI thread, and placing it when it is ready.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use dolf_config::Config;
use dolf_session::{
    Program, Session, SessionError, SessionEvent, SessionId, SessionManager, SessionSpec,
    SessionState,
};
use dolf_term::{GridSize, TerminalConfig};
use dolf_ui::{PaneId, grid_for, padding_px};
use dolf_window::{Control, Waker, Window};
use tracing::{debug, info, warn};

use super::list::{MAX_TABS, Tabs};
use super::tab::{Tab, TabContent, TabId};
use crate::app::views::{self, NewSessionState};
use crate::app::{Fatal, Shared, StartError, Terminal, lock, thread_error, with_session};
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
    let (program, args) = shell::resolve(config)?;
    let cwd = shell::launch_directory(cwd, config);
    let shell_name = shell_name(&program);
    let folder = folder_name(cwd.as_deref());
    let spec = SessionSpec {
        program: Program {
            path: program,
            args,
        },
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

/// What a starter's result for a pane leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StartOutcome {
    /// The pane gets its running session.
    Attach,
    /// The pane (or its tab) was closed before: only its session, if one started, is closed.
    Orphan,
    /// The pane is closed (with its tab, if it is the tab's last): its shell already ended, or
    /// could not start while other panes remain (or the window is closing).
    CloseTab,
    /// The only pane of the only tab could not start its shell: the app ends and reports it.
    Fatal,
}

/// The outcome for `pane` of a start that failed (`exited` is `None`) or started a session that
/// has (`Some(true)`) or has not (`Some(false)`) ended already.
pub(super) fn start_outcome(
    tabs: &Tabs,
    pane: PaneId,
    closing: bool,
    exited: Option<bool>,
) -> StartOutcome {
    let Some(tab) = tabs.tab_of(pane) else {
        return StartOutcome::Orphan;
    };
    let only = tabs.len() == 1 && tabs.get(tab).is_some_and(|t| t.panes().len() == 1);
    match exited {
        // While the window closes, a starter that lost the race with the closer fails with
        // `Closed`: that is no failure to report.
        None if only && !closing => StartOutcome::Fatal,
        None | Some(true) => StartOutcome::CloseTab,
        Some(false) => StartOutcome::Attach,
    }
}

impl Terminal {
    /// The grid a new terminal tab starts with: the whole pane area's from the cell metrics,
    /// else the focused pane's, else the first tab's.
    fn new_tab_grid(&self) -> GridSize {
        let full = self
            .metrics()
            .and_then(|cell| grid_for(self.chrome.pane_size(), cell, padding_px(self.dpi)));
        full.or_else(|| self.tabs.focused_pane().map(|pane| pane.screen.grid()))
            .unwrap_or(self.spawn_grid)
    }

    /// `NewTab` (`+`, `Ctrl+Shift+T` and the sidebar's New session, E9): opens the New session
    /// view at the end and activates it; its branch is read on a thread of its own. With
    /// [`MAX_TABS`] open it does nothing.
    pub(in crate::app) fn open_new_session(&mut self, window: &Window) -> Control {
        // Without the file system: a check on the UI thread could block on a network path. The
        // shell's start checks the folder again (`shell::launch_directory`).
        let configured = self.config.starting_directory.clone();
        let folder = views::initial_folder(&self.tabs, self.last_shell_tab, || {
            configured.or_else(dolf_platform::paths::home_dir)
        });
        let mut view = NewSessionState::new(folder);
        view.selected_agent = views::agent_index(self.state.last_agent.as_deref());
        let Some(id) = self.tabs.new_view(TabContent::NewSession(view)) else {
            debug!(
                max = MAX_TABS,
                "new session ignored: the tab limit is reached"
            );
            return Control::Idle;
        };
        self.read_branch(id);
        info!(
            tab = id.0,
            tabs = self.tabs.len(),
            "new session view opened"
        );
        match self.tabs.index_of(id) {
            Some(index) => self.show_tab(window, index),
            None => Control::Idle,
        }
    }

    /// Open terminal (or Enter) in the New session tab `id`: the folder and agent are saved in
    /// `state.toml` (off the UI thread), and the tab becomes a terminal tab in the same place,
    /// whose shell starts in the folder (or the fallback, if it is gone by then). Nothing is
    /// typed into the shell.
    pub(in crate::app) fn open_terminal_from(&mut self, window: &Window, id: TabId) -> Control {
        if self.tabs.get(id).and_then(Tab::new_session).is_none() {
            return Control::Idle;
        }
        let grid = self.new_tab_grid();
        let Some(TabContent::NewSession(view)) = self.tabs.make_terminal(id, grid) else {
            return Control::Idle;
        };
        let Some(pane) = self.tabs.get(id).and_then(Tab::focused_pane_id) else {
            return Control::Idle;
        };
        self.remember(&view);
        let cwd = views::acceptable_folder(&view.folder).then_some(view.folder);
        let started = spawn_starter(
            &self.shared,
            &self.waker,
            &self.config,
            self.session_config.clone(),
            pane,
            grid,
            cwd,
        );
        if let Err(err) = started {
            warn!(error = %err, "terminal not opened");
            return self.remove_tab(window, id);
        }
        info!(
            tab = id.0,
            tabs = self.tabs.len(),
            "terminal opened from new session"
        );
        if self.tabs.active().is_some_and(|tab| tab.id == id) {
            // The pane is a terminal's now: the grid, the text cursor area and the title.
            return self.enter_active(window);
        }
        self.relayout(window, self.client);
        self.redraw()
    }

    /// A starter thread delivered `result` for the pane `pane`.
    pub(in crate::app) fn on_started(
        &mut self,
        window: &Window,
        pane: PaneId,
        result: Result<Launched, StartError>,
    ) -> Control {
        // Whether the session already ended: its `Exited` came before this result, when no pane
        // had the session, and was dropped. A session the manager no longer holds counts too.
        let exited = result.as_ref().ok().map(|launched| {
            with_session(&self.shared, Some(launched.session), |s| {
                matches!(s.state(), SessionState::Exited(_))
            })
            .unwrap_or(true)
        });
        let outcome = start_outcome(&self.tabs, pane, self.closing, exited);
        let (launched, tab) = match (outcome, result, self.tabs.tab_of(pane)) {
            (StartOutcome::Attach, Ok(launched), Some(tab)) => (launched, tab),
            (StartOutcome::Fatal, Err(err), _) => {
                self.fatal = Some(Fatal::Start(err));
                return Control::Exit;
            }
            (StartOutcome::CloseTab, Ok(launched), Some(tab)) => {
                info!(
                    tab = tab.0,
                    pane = pane.0,
                    session = launched.session.0,
                    "shell ended before its pane attached; pane closed"
                );
                self.close_session(launched.session);
                // Only the pane, unless it is its tab's last.
                return self.close_pane(window, tab, pane);
            }
            (StartOutcome::CloseTab, Err(err), Some(tab)) => {
                warn!(tab = tab.0, pane = pane.0, error = %err, "pane shell not started; pane closed");
                return self.close_pane(window, tab, pane);
            }
            (_, Ok(launched), _) => {
                // The pane (or its tab) was closed before its shell started: only the session
                // is closed, every other pane is untouched.
                debug!(
                    pane = pane.0,
                    session = launched.session.0,
                    "shell of a closed pane closed"
                );
                self.close_session(launched.session);
                return Control::Idle;
            }
            // A closed pane whose start failed; the other combinations do not occur.
            (_, Err(_), _) => return Control::Idle,
        };
        let id = launched.session;
        let shared = &self.shared;
        let Some(p) = self.tabs.pane_mut(tab, pane) else {
            // Only a terminal tab's pane starts a shell; never reached, but a session is never
            // left running without a pane.
            self.close_session(id);
            return Control::Idle;
        };
        debug!(
            tab = tab.0,
            pane = pane.0,
            session = id.0,
            "session started"
        );
        p.session = Some(id);
        p.shell_name = launched.shell_name;
        p.folder = launched.folder;
        p.cwd = launched.cwd;
        let grid = p.screen.grid();
        if grid != p.spawn_grid
            && let Some(Err(err)) = with_session(shared, Some(id), |s| s.resize(grid))
        {
            debug!(error = %err, "session resize not applied");
        }
        for key in std::mem::take(&mut p.pending_keys) {
            if !matches!(
                with_session(shared, Some(id), |s| s.send_key(&key)),
                Some(Ok(()))
            ) {
                debug!("early keys dropped");
                break;
            }
        }
        // The session's first events may have arrived before this result and were dropped (no
        // pane had the session yet). Unacknowledged, they would hold back every later output
        // and title event, so the current state is taken now: reading the terminal
        // acknowledges them, and an early OSC 52 copy, from before the pane existed, is dropped.
        let title = with_session(shared, Some(id), |s| {
            let _ = s.take_clipboard();
            s.with_terminal(|t| t.title().map(str::to_owned))
        })
        .flatten();
        p.dirty = true;
        p.title = title.unwrap_or_default();
        p.changed_at = Instant::now();
        if self.tabs.active().is_some_and(|t| t.id == tab) {
            return self.enter_active(window);
        }
        // Its tab and sidebar row show the shell's name and folder now.
        self.redraw()
    }
}
