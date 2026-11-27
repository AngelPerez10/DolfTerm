//! The terminal tabs of the window: each tab owns its pane, its input state and (once its
//! starter thread delivered it) its session; [`Tabs`] keeps them in order with one active.
//!
//! The tab lifecycle of the app (opening a tab and starting its shell, switching, closing and
//! closing its session off the UI thread) is also here, as more methods of [`Terminal`].
//!
//! Security rule S19: at most [`MAX_TABS`] tabs; auto-repeat never opens or closes one
//! (`dolf_ui::shortcut`); every tab resolves its shell with `shell::resolve`; a closed tab's
//! session closes on a thread of its own, within `CLOSE_LIMIT`, without blocking the UI.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use dolf_config::Config;
use dolf_session::{
    Session, SessionError, SessionEvent, SessionId, SessionManager, SessionSpec, SessionState,
};
use dolf_term::{GridSize, KeyEvent, TerminalConfig};
use dolf_ui::{Composition, PointerController, TerminalPane, grid_for, padding_px};
use dolf_window::{Control, Waker, Window, wheel_scroll_lines};
use tracing::{debug, info, warn};

use super::agents::AgentTrack;
use super::input::Keyboard;
use super::views::{self, NewSessionState, UsageState};
use super::{Fatal, Shared, StartError, Terminal, lock, merge, thread_error, with_session};
use crate::shell;

/// Most tabs open at once (S19). One more `NewTab` does nothing.
pub(crate) const MAX_TABS: usize = 32;

/// A tab's id: from 1, never reused. Not a [`SessionId`]: a tab exists before its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct TabId(pub(crate) u64);

/// One tab: a terminal, or a view (New session, Agent usage) that runs nothing.
#[derive(Debug)]
pub(crate) struct Tab {
    pub(crate) id: TabId,
    /// The title the shell set (sanitised by `dolf-term`); empty if none, and always for a
    /// view (its label is fixed). Never logged (S17).
    pub(crate) title: String,
    /// When the title last changed (or the tab opened).
    pub(crate) changed_at: Instant,
    /// The shell rang the bell while the tab was in the background; cleared on activation.
    pub(crate) bell: bool,
    pub(crate) content: TabContent,
}

/// What a tab holds.
#[derive(Debug)]
pub(crate) enum TabContent {
    Terminal(TerminalTab),
    NewSession(NewSessionState),
    // Boxed: its summary is much larger than the other variants.
    Usage(Box<UsageState>),
}

/// The terminal of a terminal tab: its pane, its input state and (once its starter thread
/// delivered it) its session.
#[derive(Debug)]
pub(crate) struct TerminalTab {
    /// Set once the starter thread delivered the session.
    pub(crate) session: Option<SessionId>,
    pub(crate) pane: TerminalPane,
    /// The VT and win32-input-mode key translators.
    pub(crate) keyboard: Keyboard,
    /// Selection, mouse reporting and wheel scrolling from the pointer events.
    pub(crate) pointer: PointerController,
    /// The IME's provisional text, drawn over every rendered frame while it lasts (S13: never
    /// sent, never logged).
    pub(crate) composition: Option<Composition>,
    /// Keys typed before the session existed.
    pub(crate) pending_keys: Vec<KeyEvent>,
    /// The shell's program name without extension (`cmd`, `pwsh`); empty until started.
    pub(crate) shell_name: String,
    /// The last component of the folder the shell started in; empty until started. Never
    /// logged (S17).
    pub(crate) folder: String,
    /// The folder the shell really started in (`None` until started, or when it inherited the
    /// app's). Never logged.
    pub(crate) cwd: Option<PathBuf>,
    /// Output arrived while the tab was in the background: its frame is rendered again when
    /// it is activated.
    pub(crate) dirty: bool,
    /// The grid the session is spawned with (the pane's grid when the tab opened).
    pub(crate) spawn_grid: GridSize,
    /// The agent running in the session and what it is doing, for the sidebar.
    pub(crate) agent: AgentTrack,
}

impl TerminalTab {
    fn new(grid: GridSize) -> TerminalTab {
        TerminalTab {
            session: None,
            pane: TerminalPane::new(grid),
            keyboard: Keyboard::default(),
            pointer: PointerController::new(wheel_scroll_lines()),
            composition: None,
            pending_keys: Vec::new(),
            shell_name: String::new(),
            folder: String::new(),
            cwd: None,
            dirty: false,
            spawn_grid: grid,
            agent: AgentTrack::default(),
        }
    }
}

impl Tab {
    fn new(id: TabId, content: TabContent) -> Tab {
        Tab {
            id,
            title: String::new(),
            changed_at: Instant::now(),
            bell: false,
            content,
        }
    }

    pub(crate) fn terminal(&self) -> Option<&TerminalTab> {
        match &self.content {
            TabContent::Terminal(t) => Some(t),
            _ => None,
        }
    }

    pub(crate) fn terminal_mut(&mut self) -> Option<&mut TerminalTab> {
        match &mut self.content {
            TabContent::Terminal(t) => Some(t),
            _ => None,
        }
    }

    pub(crate) fn new_session(&self) -> Option<&NewSessionState> {
        match &self.content {
            TabContent::NewSession(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn new_session_mut(&mut self) -> Option<&mut NewSessionState> {
        match &mut self.content {
            TabContent::NewSession(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn usage(&self) -> Option<&UsageState> {
        match &self.content {
            TabContent::Usage(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn usage_mut(&mut self) -> Option<&mut UsageState> {
        match &mut self.content {
            TabContent::Usage(s) => Some(s),
            _ => None,
        }
    }

    /// The session of a terminal tab, once started.
    pub(crate) fn session(&self) -> Option<SessionId> {
        self.terminal().and_then(|t| t.session)
    }

    pub(crate) fn is_terminal(&self) -> bool {
        matches!(self.content, TabContent::Terminal(_))
    }
}

/// The tabs in display order, with the index of the active one.
#[derive(Debug, Default)]
pub(crate) struct Tabs {
    list: Vec<Tab>,
    active: usize,
    /// The id the next tab gets.
    next_id: u64,
}

impl Tabs {
    /// Adds a terminal tab at the end (not activated) and returns its id; `None` when
    /// [`MAX_TABS`] are open.
    pub(crate) fn new_tab(&mut self, grid: GridSize) -> Option<TabId> {
        self.push(TabContent::Terminal(TerminalTab::new(grid)))
    }

    /// Adds a view tab at the end (not activated); `None` when [`MAX_TABS`] are open.
    pub(crate) fn new_view(&mut self, content: TabContent) -> Option<TabId> {
        self.push(content)
    }

    fn push(&mut self, content: TabContent) -> Option<TabId> {
        if self.list.len() >= MAX_TABS {
            return None;
        }
        self.next_id += 1;
        let id = TabId(self.next_id);
        self.list.push(Tab::new(id, content));
        Some(id)
    }

    /// Turns the tab `id` into a terminal tab with `grid`, in the same place and with the same
    /// id (Open terminal in New session). Returns what it held; `None` if there is no such tab.
    pub(crate) fn make_terminal(&mut self, id: TabId, grid: GridSize) -> Option<TabContent> {
        let tab = self.by_id(id)?;
        tab.title.clear();
        tab.changed_at = Instant::now();
        tab.bell = false;
        Some(std::mem::replace(
            &mut tab.content,
            TabContent::Terminal(TerminalTab::new(grid)),
        ))
    }

    /// Removes the tab `id` and returns its session, if it had one. When it was active, the
    /// tab to its right becomes active, or the one to its left if it was the last.
    pub(crate) fn close(&mut self, id: TabId) -> Option<SessionId> {
        let index = self.index_of(id)?;
        let tab = self.list.remove(index);
        if index < self.active || self.active >= self.list.len() {
            self.active = self.active.saturating_sub(1);
        }
        tab.session()
    }

    pub(crate) fn active(&self) -> Option<&Tab> {
        self.list.get(self.active)
    }

    pub(crate) fn active_mut(&mut self) -> Option<&mut Tab> {
        self.list.get_mut(self.active)
    }

    /// The active tab's terminal; `None` when the active tab is a view.
    pub(crate) fn active_terminal(&self) -> Option<&TerminalTab> {
        self.active().and_then(Tab::terminal)
    }

    pub(crate) fn active_terminal_mut(&mut self) -> Option<&mut TerminalTab> {
        self.active_mut().and_then(Tab::terminal_mut)
    }

    pub(crate) fn active_index(&self) -> usize {
        self.active
    }

    /// Makes the tab at `index` active; `false` if there is none.
    pub(crate) fn activate(&mut self, index: usize) -> bool {
        if index >= self.list.len() {
            return false;
        }
        self.active = index;
        true
    }

    /// Activates the next tab, wrapping to the first.
    pub(crate) fn next(&mut self) {
        if !self.list.is_empty() {
            self.active = (self.active + 1) % self.list.len();
        }
    }

    /// Activates the previous tab, wrapping to the last.
    pub(crate) fn prev(&mut self) {
        if !self.list.is_empty() {
            self.active = (self.active + self.list.len() - 1) % self.list.len();
        }
    }

    /// The terminal tab whose session is `session`.
    pub(crate) fn by_session(&mut self, session: SessionId) -> Option<&mut Tab> {
        self.list.iter_mut().find(|t| t.session() == Some(session))
    }

    pub(crate) fn by_id(&mut self, id: TabId) -> Option<&mut Tab> {
        self.list.iter_mut().find(|t| t.id == id)
    }

    pub(crate) fn get(&self, id: TabId) -> Option<&Tab> {
        self.list.iter().find(|t| t.id == id)
    }

    pub(crate) fn index_of(&self, id: TabId) -> Option<usize> {
        self.list.iter().position(|t| t.id == id)
    }

    pub(crate) fn len(&self) -> usize {
        self.list.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Tab> {
        self.list.iter()
    }

    /// The terminals of the terminal tabs, with their tab ids.
    pub(crate) fn terminals_mut(&mut self) -> impl Iterator<Item = (TabId, &mut TerminalTab)> {
        self.list.iter_mut().filter_map(|t| match &mut t.content {
            TabContent::Terminal(term) => Some((t.id, term)),
            _ => None,
        })
    }
}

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
fn shell_name(program: &Path) -> String {
    program
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

/// The last component of the starting folder (`cwd`, or the app's own when the shell
/// inherits it); a drive root is shown whole.
fn folder_name(cwd: Option<&Path>) -> String {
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
        program,
        args,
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
fn spawn_unlocked(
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

/// Starts the shell of `tab` on a `dolf-start` thread, in `cwd` if given (see
/// [`start_session`]), which queues the result in [`Shared::started`] and wakes the UI.
pub(crate) fn spawn_starter(
    shared: &Arc<Shared>,
    waker: &Waker,
    config: &Config,
    terminal: TerminalConfig,
    tab: TabId,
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
            lock(&shared_.started).push_back((tab, result));
            waker.wake();
        })
        .map_err(|e| thread_error(&e))?;
    shared.keep(starter);
    Ok(())
}

/// What a starter's result for a tab leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartOutcome {
    /// The tab gets its running session.
    Attach,
    /// The tab was closed before: only its session, if one started, is closed.
    Orphan,
    /// The tab is closed: its shell already ended, or could not start while other tabs remain
    /// (or the window is closing).
    CloseTab,
    /// The only tab could not start its shell: the app ends and reports it.
    Fatal,
}

/// The outcome for `tab` of a start that failed (`exited` is `None`) or started a session that
/// has (`Some(true)`) or has not (`Some(false)`) ended already.
fn start_outcome(tabs: &Tabs, tab: TabId, closing: bool, exited: Option<bool>) -> StartOutcome {
    if tabs.index_of(tab).is_none() {
        return StartOutcome::Orphan;
    }
    match exited {
        // While the window closes, a starter that lost the race with the closer fails with
        // `Closed`: that is no failure to report.
        None if tabs.len() == 1 && !closing => StartOutcome::Fatal,
        None | Some(true) => StartOutcome::CloseTab,
        Some(false) => StartOutcome::Attach,
    }
}

impl Terminal {
    /// The grid a new terminal tab starts with: the active pane's, else the pane's from the
    /// cell metrics (a view is active), else the first tab's.
    fn new_tab_grid(&self) -> GridSize {
        if let Some(term) = self.tabs.active_terminal() {
            return term.pane.grid();
        }
        self.metrics()
            .and_then(|cell| grid_for(self.chrome.pane_size(), cell, padding_px(self.dpi)))
            .unwrap_or(self.spawn_grid)
    }

    /// `NewTab` (`+`, `Ctrl+Shift+T` and the sidebar's New session, E9): opens the New session
    /// view at the end and activates it; its branch is read on a thread of its own. With
    /// [`MAX_TABS`] open it does nothing.
    pub(super) fn open_new_session(&mut self, window: &Window) -> Control {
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
    pub(super) fn open_terminal_from(&mut self, window: &Window, id: TabId) -> Control {
        if self.tabs.get(id).and_then(Tab::new_session).is_none() {
            return Control::Idle;
        }
        let grid = self.new_tab_grid();
        let Some(TabContent::NewSession(view)) = self.tabs.make_terminal(id, grid) else {
            return Control::Idle;
        };
        self.remember(&view);
        let cwd = views::acceptable_folder(&view.folder).then_some(view.folder);
        let started = spawn_starter(
            &self.shared,
            &self.waker,
            &self.config,
            self.session_config.clone(),
            id,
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

    /// `CloseTab`: closes the active tab; the last one closes the window.
    pub(super) fn close_active_tab(&mut self, window: &Window) -> Control {
        if self.tabs.len() <= 1 {
            return self.on_close();
        }
        match self.tabs.active().map(|tab| tab.id) {
            Some(id) => self.remove_tab(window, id),
            None => Control::Idle,
        }
    }

    /// `NextTab` (`forward`) or `PrevTab`.
    pub(super) fn cycle_tab(&mut self, window: &Window, forward: bool) -> Control {
        if self.tabs.len() <= 1 {
            return Control::Idle;
        }
        let left = self.leave_active(window);
        if forward {
            self.tabs.next();
        } else {
            self.tabs.prev();
        }
        merge(left, self.enter_active(window))
    }

    /// Activates the tab at `index`.
    pub(super) fn show_tab(&mut self, window: &Window, index: usize) -> Control {
        if index == self.tabs.active_index() || index >= self.tabs.len() {
            return Control::Idle;
        }
        let left = self.leave_active(window);
        self.tabs.activate(index);
        merge(left, self.enter_active(window))
    }

    /// Before the active tab stops being active: its pointer press is cancelled (releasing the
    /// buttons the application saw pressed) and its composition is cleared; a view forgets its
    /// hover and press.
    fn leave_active(&mut self, window: &Window) -> Control {
        let releases = match self.tabs.active_terminal_mut() {
            Some(term) => term.pointer.cancel(),
            None => Vec::new(),
        };
        if let Some(tab) = self.tabs.active_mut() {
            if let Some(view) = tab.new_session_mut() {
                view.forget_pointer();
            }
            if let Some(usage) = tab.usage_mut() {
                usage.forget_pointer();
            }
        }
        // The buttons the old tab's terminal owned are no one's now.
        self.chrome.on_terminal_cancel();
        let control = self.apply_pointer(window, releases);
        self.clear_composition();
        control
    }

    /// The tab just activated: the chrome laid out again (the tab count may have changed), the
    /// tab rendered, its bell cleared and its title shown. A terminal tab becomes the one whose
    /// folder the next New session starts in, and its agent's Done is seen (cleared).
    fn enter_active(&mut self, window: &Window) -> Control {
        self.relayout(window, self.client);
        if let Some(tab) = self.tabs.active_mut() {
            tab.bell = false;
            if let Some(term) = tab.terminal_mut() {
                term.dirty = false;
                term.agent.on_activate(Instant::now());
                self.last_shell_tab = Some(tab.id);
            }
        }
        self.render();
        self.show_title(window);
        self.redraw()
    }

    /// Removes the tab `id` and closes its session; activates its neighbour if it was active.
    /// `Exit` when it was the last tab.
    pub(super) fn remove_tab(&mut self, window: &Window, id: TabId) -> Control {
        let was_active = self.tabs.active().is_some_and(|tab| tab.id == id);
        let mut control = Control::Idle;
        if was_active && !self.closing {
            control = self.leave_active(window);
        }
        let Some(index) = self.tabs.index_of(id) else {
            return control;
        };
        if let Some(session) = self.tabs.close(id) {
            self.close_session(session);
        }
        // Tab indices moved: a press or hover on one would act on its neighbour.
        self.chrome.on_tab_removed();
        info!(tab = id.0, index, tabs = self.tabs.len(), "tab closed");
        if self.tabs.is_empty() {
            return Control::Exit;
        }
        if was_active && !self.closing {
            control = merge(control, self.enter_active(window));
        } else {
            // One tab fewer in the title bar and the sidebar.
            self.relayout(window, self.client);
            control = merge(control, self.redraw());
        }
        control
    }

    /// Takes `session` out of the manager and closes it on a thread of its own (S19), which
    /// `Shared::shutdown` joins. Nothing to do once the window's closer took the manager.
    fn close_session(&self, session: SessionId) {
        let taken = lock(&self.shared.sessions)
            .as_mut()
            .and_then(|m| m.take(session));
        let Some(taken) = taken else {
            return;
        };
        taken.begin_close();
        let closer = thread::Builder::new()
            .name("dolf-close-tab".into())
            .spawn(move || {
                let status = taken.close();
                debug!(
                    session = session.0,
                    kind = super::exit_kind(&status),
                    "tab session closed"
                );
            });
        match closer {
            Ok(handle) => self.shared.keep(handle),
            // The closure, and with it the session, was dropped: dropping closes it here.
            Err(err) => warn!(code = err.raw_os_error(), "tab closer not started"),
        }
    }

    /// A starter thread delivered `result` for `tab`.
    pub(super) fn on_started(
        &mut self,
        window: &Window,
        tab: TabId,
        result: Result<Launched, StartError>,
    ) -> Control {
        // Whether the session already ended: its `Exited` came before this result, when no tab
        // had the session, and was dropped. A session the manager no longer holds counts too.
        let exited = result.as_ref().ok().map(|launched| {
            with_session(&self.shared, Some(launched.session), |s| {
                matches!(s.state(), SessionState::Exited(_))
            })
            .unwrap_or(true)
        });
        let launched = match (start_outcome(&self.tabs, tab, self.closing, exited), result) {
            (StartOutcome::Attach, Ok(launched)) => launched,
            (StartOutcome::Orphan, Ok(launched)) => {
                // The tab was closed before its shell started.
                self.close_session(launched.session);
                return Control::Idle;
            }
            (StartOutcome::Fatal, Err(err)) => {
                self.fatal = Some(Fatal::Start(err));
                return Control::Exit;
            }
            (StartOutcome::CloseTab, Ok(launched)) => {
                info!(
                    tab = tab.0,
                    session = launched.session.0,
                    "shell ended before its tab attached; tab closed"
                );
                self.close_session(launched.session);
                return self.remove_tab(window, tab);
            }
            (StartOutcome::CloseTab, Err(err)) => {
                warn!(tab = tab.0, error = %err, "tab shell not started; tab closed");
                return self.remove_tab(window, tab);
            }
            // A closed tab whose start failed; the other pairs do not occur.
            (StartOutcome::Orphan | StartOutcome::Attach | StartOutcome::Fatal, _) => {
                return Control::Idle;
            }
        };
        let id = launched.session;
        if !self.tabs.get(tab).is_some_and(Tab::is_terminal) {
            // Only a terminal tab starts a shell; never reached, but a session is never left
            // running without a tab.
            self.close_session(id);
            return Control::Idle;
        }
        let shared = &self.shared;
        let Some(entry) = self.tabs.by_id(tab) else {
            return Control::Idle;
        };
        let Some(t) = entry.terminal_mut() else {
            return Control::Idle;
        };
        debug!(tab = tab.0, session = id.0, "session started");
        t.session = Some(id);
        t.shell_name = launched.shell_name;
        t.folder = launched.folder;
        t.cwd = launched.cwd;
        let grid = t.pane.grid();
        if grid != t.spawn_grid
            && let Some(Err(err)) = with_session(shared, Some(id), |s| s.resize(grid))
        {
            debug!(error = %err, "session resize not applied");
        }
        for key in std::mem::take(&mut t.pending_keys) {
            if !matches!(
                with_session(shared, Some(id), |s| s.send_key(&key)),
                Some(Ok(()))
            ) {
                debug!("early keys dropped");
                break;
            }
        }
        // The session's first events may have arrived before this result and were dropped (no
        // tab had the session yet). Unacknowledged, they would hold back every later output
        // and title event, so the current state is taken now: reading the terminal
        // acknowledges them, and an early OSC 52 copy, from before the tab existed, is dropped.
        let title = with_session(shared, Some(id), |s| {
            let _ = s.take_clipboard();
            s.with_terminal(|t| t.title().map(str::to_owned))
        })
        .flatten();
        t.dirty = true;
        entry.title = title.unwrap_or_default();
        entry.changed_at = Instant::now();
        if self.tabs.active().is_some_and(|t| t.id == tab) {
            return self.enter_active(window);
        }
        // Its tab and sidebar row show the shell's name and folder now.
        self.redraw()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> GridSize {
        GridSize::new(80, 24)
    }

    fn three() -> (Tabs, [TabId; 3]) {
        let mut tabs = Tabs::default();
        let ids = [(); 3].map(|()| tabs.new_tab(grid()).unwrap());
        (tabs, ids)
    }

    fn active(tabs: &Tabs) -> TabId {
        tabs.active().unwrap().id
    }

    #[test]
    fn closing_active_tab_activates_right_neighbour() {
        let (mut tabs, [a, b, c]) = three();
        assert!(tabs.activate(1));
        assert_eq!(active(&tabs), b);
        assert_eq!(tabs.close(b), None, "b never had a session");
        assert_eq!(active(&tabs), c);
        let _ = tabs.close(c);
        assert_eq!(active(&tabs), a, "the last tab falls back to its left");
        let _ = tabs.close(a);
        assert!(tabs.active().is_none());
        assert!(tabs.is_empty());
    }

    #[test]
    fn closing_another_tab_keeps_the_active_one() {
        let (mut tabs, [a, b, c]) = three();
        assert!(tabs.activate(2));
        let _ = tabs.close(a);
        assert_eq!(active(&tabs), c);
        assert!(tabs.activate(0));
        let _ = tabs.close(c);
        assert_eq!(active(&tabs), b);
        assert_eq!(tabs.close(c), None, "already closed");
        assert_eq!(tabs.len(), 1);
    }

    #[test]
    fn close_returns_the_session() {
        let (mut tabs, [a, ..]) = three();
        tabs.by_id(a).unwrap().terminal_mut().unwrap().session = Some(SessionId(7));
        assert!(tabs.by_session(SessionId(7)).is_some());
        assert_eq!(tabs.close(a), Some(SessionId(7)));
        assert!(tabs.by_session(SessionId(7)).is_none());
    }

    #[test]
    fn tabs_are_capped_at_32() {
        let mut tabs = Tabs::default();
        let ids: Vec<_> = (0..MAX_TABS).map(|_| tabs.new_tab(grid())).collect();
        assert!(ids.iter().all(Option::is_some));
        assert_eq!(tabs.len(), 32);
        assert_eq!(tabs.new_tab(grid()), None);
        assert_eq!(tabs.len(), 32);
        // Ids are never reused.
        let _ = tabs.close(ids[0].unwrap());
        let again = tabs.new_tab(grid()).unwrap();
        assert!(ids.iter().all(|id| *id != Some(again)));
    }

    #[test]
    fn next_and_prev_wrap() {
        let (mut tabs, _) = three();
        assert!(tabs.activate(2));
        tabs.next();
        assert_eq!(tabs.active_index(), 0);
        tabs.prev();
        assert_eq!(tabs.active_index(), 2);
        tabs.prev();
        assert_eq!(tabs.active_index(), 1);
        assert!(!tabs.activate(3));
        assert_eq!(tabs.active_index(), 1);
    }

    #[test]
    fn a_start_failure_is_fatal_only_for_the_only_tab() {
        let (mut tabs, [a, b, c]) = three();
        assert_eq!(start_outcome(&tabs, b, false, None), StartOutcome::CloseTab);
        let _ = tabs.close(b);
        let _ = tabs.close(c);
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
        let (mut tabs, [a, b, _]) = three();
        assert_eq!(
            start_outcome(&tabs, a, false, Some(false)),
            StartOutcome::Attach
        );
        assert_eq!(
            start_outcome(&tabs, a, false, Some(true)),
            StartOutcome::CloseTab
        );
        let _ = tabs.close(b);
        assert_eq!(
            start_outcome(&tabs, b, false, Some(false)),
            StartOutcome::Orphan
        );
        assert_eq!(
            start_outcome(&tabs, b, false, Some(true)),
            StartOutcome::Orphan
        );
    }

    /// The Command Prompt, through the same resolution as the tabs.
    fn cmd_spec(args: &[&str]) -> SessionSpec {
        let config = Config {
            default_shell: Some("Command Prompt".into()),
            ..Config::default()
        };
        let (program, _) = shell::resolve(&config).unwrap();
        SessionSpec {
            program,
            args: args.iter().map(std::ffi::OsString::from).collect(),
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
}
