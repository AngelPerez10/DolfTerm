//! The terminal tabs of the window: each tab owns its pane, its input state and (once its
//! starter thread delivered it) its session; [`Tabs`] keeps them in order with one active.
//!
//! The tab lifecycle of the app (opening a tab and starting its shell, switching, closing and
//! closing its session off the UI thread) is also here, as more methods of [`Terminal`].
//!
//! Security rule S19: at most [`MAX_TABS`] tabs; auto-repeat never opens or closes one
//! (`dolf_ui::shortcut`); every tab resolves its shell with `shell::resolve`; a closed tab's
//! session closes on a thread of its own, within `CLOSE_LIMIT`, without blocking the UI.

use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use dolf_config::Config;
use dolf_session::{SessionError, SessionId, SessionSpec};
use dolf_term::{GridSize, KeyEvent, TerminalConfig};
use dolf_ui::{Composition, PointerController, TerminalPane};
use dolf_window::{Control, Waker, Window, wheel_scroll_lines};
use tracing::{debug, info, warn};

use super::input::Keyboard;
use super::{Fatal, Shared, StartError, Terminal, lock, merge, thread_error, with_session};
use crate::shell;

/// Most tabs open at once (S19). One more `NewTab` does nothing.
pub(crate) const MAX_TABS: usize = 32;

/// A tab's id: from 1, never reused. Not a [`SessionId`]: a tab exists before its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct TabId(pub(crate) u64);

/// One terminal tab.
#[derive(Debug)]
pub(crate) struct Tab {
    pub(crate) id: TabId,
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
    /// The title the shell set (sanitised by `dolf-term`); empty if none. Never logged (S17).
    pub(crate) title: String,
    /// The shell's program name without extension (`cmd`, `pwsh`); empty until started.
    pub(crate) shell_name: String,
    /// The last component of the folder the shell started in; empty until started. Never
    /// logged (S17).
    pub(crate) folder: String,
    /// When the title last changed (or the tab opened).
    pub(crate) changed_at: Instant,
    /// The shell rang the bell while the tab was in the background; cleared on activation.
    pub(crate) bell: bool,
    /// Output arrived while the tab was in the background: its frame is rendered again when
    /// it is activated.
    pub(crate) dirty: bool,
    /// The grid the session is spawned with (the pane's grid when the tab opened).
    pub(crate) spawn_grid: GridSize,
}

impl Tab {
    fn new(id: TabId, grid: GridSize) -> Tab {
        Tab {
            id,
            session: None,
            pane: TerminalPane::new(grid),
            keyboard: Keyboard::default(),
            pointer: PointerController::new(wheel_scroll_lines()),
            composition: None,
            pending_keys: Vec::new(),
            title: String::new(),
            shell_name: String::new(),
            folder: String::new(),
            changed_at: Instant::now(),
            bell: false,
            dirty: false,
            spawn_grid: grid,
        }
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
    /// Adds a tab at the end (not activated) and returns its id; `None` when [`MAX_TABS`] are
    /// open.
    pub(crate) fn new_tab(&mut self, grid: GridSize) -> Option<TabId> {
        if self.list.len() >= MAX_TABS {
            return None;
        }
        self.next_id += 1;
        let id = TabId(self.next_id);
        self.list.push(Tab::new(id, grid));
        Some(id)
    }

    /// Removes the tab `id` and returns its session, if it had one. When it was active, the
    /// tab to its right becomes active, or the one to its left if it was the last.
    pub(crate) fn close(&mut self, id: TabId) -> Option<SessionId> {
        let index = self.index_of(id)?;
        let tab = self.list.remove(index);
        if index < self.active || self.active >= self.list.len() {
            self.active = self.active.saturating_sub(1);
        }
        tab.session
    }

    pub(crate) fn active(&self) -> Option<&Tab> {
        self.list.get(self.active)
    }

    pub(crate) fn active_mut(&mut self) -> Option<&mut Tab> {
        self.list.get_mut(self.active)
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

    pub(crate) fn by_session(&mut self, session: SessionId) -> Option<&mut Tab> {
        self.list.iter_mut().find(|t| t.session == Some(session))
    }

    pub(crate) fn by_id(&mut self, id: TabId) -> Option<&mut Tab> {
        self.list.iter_mut().find(|t| t.id == id)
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
}

/// What a starter thread delivers for its tab.
#[derive(Debug)]
pub(crate) struct Launched {
    pub(crate) session: SessionId,
    pub(crate) shell_name: String,
    pub(crate) folder: String,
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
/// in the shared manager. `SessionError::Closed` once the window's closer took the manager.
fn start_session(
    shared: &Shared,
    config: &Config,
    grid: GridSize,
    terminal: TerminalConfig,
) -> Result<Launched, StartError> {
    let (program, args) = shell::resolve(config)?;
    let cwd = shell::starting_directory(config);
    let shell_name = shell_name(&program);
    let folder = folder_name(cwd.as_deref());
    let mut sessions = lock(&shared.sessions);
    let manager = sessions.as_mut().ok_or(SessionError::Closed)?;
    let session = manager.spawn(SessionSpec {
        program,
        args,
        cwd,
        size: grid,
        terminal,
    })?;
    Ok(Launched {
        session,
        shell_name,
        folder,
    })
}

/// Starts the shell of `tab` on a `dolf-start` thread, which queues the result in
/// [`Shared::started`] and wakes the UI.
pub(crate) fn spawn_starter(
    shared: &Arc<Shared>,
    waker: &Waker,
    config: &Config,
    terminal: TerminalConfig,
    tab: TabId,
    grid: GridSize,
) -> Result<(), Fatal> {
    let shared_ = Arc::clone(shared);
    let waker = waker.clone();
    let config = config.clone();
    let starter = thread::Builder::new()
        .name("dolf-start".into())
        .spawn(move || {
            let result = start_session(&shared_, &config, grid, terminal);
            lock(&shared_.started).push_back((tab, result));
            waker.wake();
        })
        .map_err(|e| thread_error(&e))?;
    shared.keep(starter);
    Ok(())
}

impl Terminal {
    /// The grid a new tab starts with: the active pane's.
    fn new_tab_grid(&self) -> GridSize {
        self.tabs
            .active()
            .map_or(self.spawn_grid, |tab| tab.pane.grid())
    }

    /// `NewTab`: opens a tab at the end, starts its shell and activates it. With
    /// [`MAX_TABS`] open it does nothing.
    pub(super) fn open_tab(&mut self, window: &Window) -> Control {
        let grid = self.new_tab_grid();
        let Some(id) = self.tabs.new_tab(grid) else {
            debug!(max = MAX_TABS, "new tab ignored: the tab limit is reached");
            return Control::Idle;
        };
        let started = spawn_starter(
            &self.shared,
            &self.waker,
            &self.config,
            self.session_config.clone(),
            id,
            grid,
        );
        if let Err(err) = started {
            warn!(error = %err, "new tab not opened");
            let _ = self.tabs.close(id);
            return Control::Idle;
        }
        info!(tab = id.0, tabs = self.tabs.len(), "tab opened");
        match self.tabs.index_of(id) {
            Some(index) => self.show_tab(window, index),
            None => Control::Idle,
        }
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
    /// buttons the application saw pressed) and its composition is cleared.
    fn leave_active(&mut self, window: &Window) -> Control {
        let releases = match self.tabs.active_mut() {
            Some(tab) => tab.pointer.cancel(),
            None => Vec::new(),
        };
        let control = self.apply_pointer(window, releases);
        self.clear_composition();
        control
    }

    /// The tab just activated: resized if the pane changed while it was in the background,
    /// rendered, its bell cleared and its title shown.
    fn enter_active(&mut self, window: &Window) -> Control {
        self.relayout_active();
        if let Some(tab) = self.tabs.active_mut() {
            tab.bell = false;
            tab.dirty = false;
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
        info!(tab = id.0, index, tabs = self.tabs.len(), "tab closed");
        if self.tabs.is_empty() {
            return Control::Exit;
        }
        if was_active && !self.closing {
            control = merge(control, self.enter_active(window));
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
        let launched = match result {
            Ok(launched) => launched,
            Err(err) => {
                // While the window closes, a starter that lost the race with the closer fails
                // with `Closed`: that is no failure to report.
                if self.tabs.len() <= 1 && !self.closing {
                    self.fatal = Some(Fatal::Start(err));
                    return Control::Exit;
                }
                warn!(tab = tab.0, error = %err, "tab shell not started; tab closed");
                return self.remove_tab(window, tab);
            }
        };
        let id = launched.session;
        let shared = &self.shared;
        let Some(t) = self.tabs.by_id(tab) else {
            // The tab was closed before its shell started.
            self.close_session(id);
            return Control::Idle;
        };
        debug!(tab = tab.0, session = id.0, "session started");
        t.session = Some(id);
        t.shell_name = launched.shell_name;
        t.folder = launched.folder;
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
        t.title = title.unwrap_or_default();
        t.changed_at = Instant::now();
        t.dirty = true;
        if self.tabs.active().is_some_and(|t| t.id == tab) {
            return self.enter_active(window);
        }
        Control::Idle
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
        tabs.by_id(a).unwrap().session = Some(SessionId(7));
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
