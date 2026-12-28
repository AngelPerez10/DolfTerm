//! The terminal tabs of the window: a terminal tab is a tree of panes, each with its grid, its
//! input state and (once its starter thread delivered it) its session; [`Tabs`] keeps the tabs
//! in order with one active. Shell starts, agent lookups and session events are keyed by
//! [`PaneId`].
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
use dolf_render::CellMetrics;
use dolf_session::{
    Session, SessionError, SessionEvent, SessionId, SessionManager, SessionSpec, SessionState,
};
use dolf_term::{GridSize, KeyEvent, TerminalConfig};
use dolf_ui::{
    Composition, FocusDir, MIN_COLS, MIN_ROWS, PaneId, PaneTree, PointerAction, PointerController,
    Separator, SplitDir, TerminalPane, grid_for, padding_px,
};
use dolf_window::{Control, RectPx, Waker, Window, wheel_scroll_lines};
use tracing::{debug, info, warn};

use super::agents::{AgentTrack, InputKind};
use super::chrome::Chrome;
use super::input::Keyboard;
use super::views::{self, NewSessionState, UsageState};
use super::{Fatal, Shared, StartError, Terminal, lock, merge, thread_error, with_session};
use crate::shell;

/// Width of the line between two panes, in physical pixels (E12: 1 px).
pub(crate) const SEPARATOR_PX: u32 = 1;
/// Width of the zone around a separator where a press drags it, in DIPs (E12: 6 DIP).
pub(crate) const SEPARATOR_GRAB_DIP: u32 = 6;

/// Most tabs open at once (S19). One more `NewTab` does nothing.
pub(crate) const MAX_TABS: usize = 32;

/// A tab's id: from 1, never reused. Not a [`SessionId`]: a tab exists before its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct TabId(pub(crate) u64);

/// One tab: a terminal (a tree of panes), or a view (New session, Agent usage) that runs
/// nothing.
#[derive(Debug)]
pub(crate) struct Tab {
    pub(crate) id: TabId,
    pub(crate) content: TabContent,
}

/// What a tab holds.
// At most `MAX_TABS` of them, each in its own `Tab`: a New session view inline costs nothing
// worth a box (a terminal's panes are on the heap already).
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub(crate) enum TabContent {
    Terminal(TerminalTab),
    NewSession(NewSessionState),
    // Boxed: its summary is much larger than the other variants.
    Usage(Box<UsageState>),
}

/// The panes of a terminal tab: the split tree, one [`Pane`] per leaf, and the focused one
/// (which gets the input and gives the tab its title, logo and bell).
#[derive(Debug)]
pub(crate) struct TerminalTab {
    pub(crate) tree: PaneTree,
    /// One per leaf of `tree`, in no particular order.
    pub(crate) panes: Vec<Pane>,
    /// Always a leaf of `tree`.
    pub(crate) focused: PaneId,
}

impl TerminalTab {
    fn new(id: PaneId, grid: GridSize) -> TerminalTab {
        TerminalTab {
            tree: PaneTree::new(id),
            panes: vec![Pane::new(id, grid)],
            focused: id,
        }
    }

    pub(crate) fn focused_pane(&self) -> Option<&Pane> {
        self.pane(self.focused)
    }

    pub(crate) fn focused_pane_mut(&mut self) -> Option<&mut Pane> {
        self.pane_mut(self.focused)
    }

    pub(crate) fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.panes.iter().find(|p| p.id == id)
    }

    pub(crate) fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|p| p.id == id)
    }

    /// Splits the focused pane 50/50, putting the pane `new` (no session yet) to its right or
    /// below it; the focus stays where it is. Refused, changing nothing, when the tab has
    /// `MAX_PANES` already or when either half of the focused pane, laid out in `area`, would
    /// hold fewer than [`MIN_COLS`] x [`MIN_ROWS`] cells of `cell` inside the padding `pad_px`.
    pub(crate) fn split(
        &mut self,
        new: PaneId,
        dir: SplitDir,
        area: RectPx,
        cell: CellMetrics,
        pad_px: f32,
    ) -> bool {
        let Some(grid) = self.focused_pane().map(|p| p.screen.grid()) else {
            return false;
        };
        // The tree checks whole cells without the padding; the padding is checked below.
        let mut tree = self.tree.clone();
        if !tree.split(self.focused, dir, new, area, whole_cell(cell)) {
            return false;
        }
        let fits = tree
            .layout(area, SEPARATOR_PX)
            .panes
            .iter()
            .filter(|(id, _)| *id == self.focused || *id == new)
            .all(|&(_, r)| {
                grid_for(rect_size(r), cell, pad_px)
                    .is_some_and(|g| g.cols >= MIN_COLS && g.rows >= MIN_ROWS)
            });
        if !fits {
            return false;
        }
        self.tree = tree;
        // The focused pane's grid until the next layout gives it its own.
        self.panes.push(Pane::new(new, grid));
        true
    }

    /// Removes the pane `pane`: its sibling takes its place in the tree and, if `pane` had the
    /// focus, the focus. Returns the removed pane; `None`, changing nothing, when `pane` is the
    /// only pane (closing it closes the tab) or not in this tab.
    pub(crate) fn remove(&mut self, pane: PaneId) -> Option<Pane> {
        let index = self.panes.iter().position(|p| p.id == pane)?;
        let sibling = self.tree.remove(pane)?;
        if self.focused == pane {
            self.focused = sibling;
        }
        Some(self.panes.swap_remove(index))
    }

    /// Places every pane in `area` (the client pixels of the tab's pane area).
    pub(crate) fn place(&mut self, area: RectPx) {
        for (id, rect) in self.tree.layout(area, SEPARATOR_PX).panes {
            if let Some(pane) = self.pane_mut(id) {
                pane.rect = rect;
            }
        }
    }
}

/// The cell size in whole pixels, rounded up: what [`PaneTree`] checks its minimum with.
fn whole_cell(cell: CellMetrics) -> (u32, u32) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let px = (
        cell.width_px.ceil().max(1.0) as u32,
        cell.height_px.ceil().max(1.0) as u32,
    );
    px
}

/// Whether a relayout that took the composing pane's corner from `before` to `after` (both
/// [`Tabs::composing_origin`]) must move the IME windows: the composition's cell may be the
/// same while the pane moved (a separator drag, a neighbour closing, the sidebar toggling).
pub(crate) fn ime_moved(before: Option<(i32, i32)>, after: Option<(i32, i32)>) -> bool {
    after.is_some() && after != before
}

/// The tree of `term` with the separator `sep` (from its layout in `area`) dragged so its line
/// starts at `to_px` (E12): as far towards it as keeps every pane at [`MIN_COLS`] x
/// [`MIN_ROWS`] cells of `cell` inside the padding `pad_px` (a pane already smaller is not made
/// smaller). `None` when nothing moves: the separator is there already, its split is gone, or
/// the minimum holds it.
pub(crate) fn dragged_tree(
    term: &TerminalTab,
    sep: &Separator,
    to_px: i32,
    area: RectPx,
    cell: CellMetrics,
    pad_px: f32,
) -> Option<PaneTree> {
    let grids = |tree: &PaneTree| -> Vec<(PaneId, GridSize)> {
        tree.layout(area, SEPARATOR_PX)
            .panes
            .iter()
            .map(|&(id, r)| {
                let grid = grid_for(rect_size(r), cell, pad_px).unwrap_or(GridSize::new(1, 1));
                (id, grid)
            })
            .collect()
    };
    let before = grids(&term.tree);
    let fits = |tree: &PaneTree| {
        grids(tree).iter().all(|(id, g)| {
            before.iter().find(|(b, _)| b == id).is_none_or(|(_, b)| {
                g.cols >= b.cols.min(MIN_COLS) && g.rows >= b.rows.min(MIN_ROWS)
            })
        })
    };
    // The tree stops the line at the minimum of bare cells; the padding is checked by `fits`.
    let mut tree = term.tree.clone();
    tree.drag_within(sep, to_px, area, whole_cell(cell), fits);
    // Compared by the layout: the same line at another ratio is no move.
    let changed = tree.layout(area, SEPARATOR_PX) != term.tree.layout(area, SEPARATOR_PX);
    changed.then_some(tree)
}

/// What the focused pane `pane` gets when another pane takes the focus: its translators forget
/// the keys they hold pending, its agent is told (the application may redraw on the focus
/// report: not the agent working) and its press ends. Returns the releases its application
/// must get.
pub(crate) fn leave_state(pane: &mut Pane, now: Instant) -> Vec<PointerAction> {
    pane.keyboard.reset();
    pane.agent.on_user_input(now, InputKind::Focus);
    pane.pointer.cancel()
}

/// What the pane `pane` gets when it takes the focus from another pane: its bell and its
/// agent's Done are seen (cleared).
pub(crate) fn enter_state(pane: &mut Pane, now: Instant) {
    pane.bell = false;
    pane.agent.on_activate(now);
    pane.agent.on_user_input(now, InputKind::Focus);
}

/// The size of `r` in pixels, at least 1 x 1 (a pane always has a grid).
pub(crate) fn rect_size(r: RectPx) -> (u32, u32) {
    let side = |v: i32| u32::try_from(v).unwrap_or(0).max(1);
    (side(r.w), side(r.h))
}

/// One pane of a terminal tab: its grid, its input state and (once its starter thread
/// delivered it) its session.
#[derive(Debug)]
pub(crate) struct Pane {
    pub(crate) id: PaneId,
    /// Where the pane lies in the client area, in pixels, from the last layout.
    pub(crate) rect: RectPx,
    /// The title the shell set (sanitised by `dolf-term`); empty if none. Never logged (S17).
    pub(crate) title: String,
    /// When the title last changed (or the pane opened).
    pub(crate) changed_at: Instant,
    /// The shell rang the bell while the pane was in the background; cleared on activation.
    pub(crate) bell: bool,
    /// Set once the starter thread delivered the session.
    pub(crate) session: Option<SessionId>,
    pub(crate) screen: TerminalPane,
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
    /// Output arrived while the pane was in the background: its frame is rendered again when
    /// it is shown.
    pub(crate) dirty: bool,
    /// The grid the session is spawned with (the pane's grid when it opened).
    pub(crate) spawn_grid: GridSize,
    /// The agent running in the session and what it is doing, for the sidebar.
    pub(crate) agent: AgentTrack,
}

impl Pane {
    fn new(id: PaneId, grid: GridSize) -> Pane {
        Pane {
            id,
            rect: RectPx::default(),
            title: String::new(),
            changed_at: Instant::now(),
            bell: false,
            session: None,
            screen: TerminalPane::new(grid),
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
        Tab { id, content }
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

    /// The focused pane of a terminal tab.
    pub(crate) fn focused_pane(&self) -> Option<&Pane> {
        self.terminal().and_then(TerminalTab::focused_pane)
    }

    pub(crate) fn focused_pane_mut(&mut self) -> Option<&mut Pane> {
        self.terminal_mut().and_then(TerminalTab::focused_pane_mut)
    }

    /// The id of a terminal tab's focused pane.
    pub(crate) fn focused_pane_id(&self) -> Option<PaneId> {
        self.terminal().map(|t| t.focused)
    }

    /// The panes of a terminal tab (none for a view).
    pub(crate) fn panes(&self) -> &[Pane] {
        self.terminal().map_or(&[], |t| t.panes.as_slice())
    }

    /// The tab's title: its focused pane's (empty for a view, whose label is fixed).
    pub(crate) fn title(&self) -> &str {
        self.focused_pane().map_or("", |p| p.title.as_str())
    }

    /// The tab's bell mark: its focused pane's.
    pub(crate) fn bell(&self) -> bool {
        self.focused_pane().is_some_and(|p| p.bell)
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

    /// The sessions of a terminal tab's panes, once started.
    pub(crate) fn sessions(&self) -> impl Iterator<Item = SessionId> + '_ {
        self.panes().iter().filter_map(|p| p.session)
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
    /// The id the next pane gets: from 1, never reused (across every tab).
    next_pane: u64,
}

impl Tabs {
    /// Adds a terminal tab with one pane at the end (not activated) and returns its id; `None`
    /// when [`MAX_TABS`] are open.
    pub(crate) fn new_tab(&mut self, grid: GridSize) -> Option<TabId> {
        if self.list.len() >= MAX_TABS {
            return None;
        }
        let pane = self.next_pane_id();
        self.push(TabContent::Terminal(TerminalTab::new(pane, grid)))
    }

    /// Adds a view tab at the end (not activated); `None` when [`MAX_TABS`] are open.
    pub(crate) fn new_view(&mut self, content: TabContent) -> Option<TabId> {
        self.push(content)
    }

    /// A pane id never given before (a refused split just leaves one unused).
    pub(crate) fn next_pane_id(&mut self) -> PaneId {
        self.next_pane += 1;
        PaneId(self.next_pane)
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

    /// Turns the tab `id` into a terminal tab with one pane of `grid`, in the same place and
    /// with the same id (Open terminal in New session). Returns what it held; `None` if there
    /// is no such tab.
    pub(crate) fn make_terminal(&mut self, id: TabId, grid: GridSize) -> Option<TabContent> {
        self.index_of(id)?;
        let pane = self.next_pane_id();
        let tab = self.by_id(id)?;
        Some(std::mem::replace(
            &mut tab.content,
            TabContent::Terminal(TerminalTab::new(pane, grid)),
        ))
    }

    /// Removes the tab `id` and returns the sessions of all its panes. When it was active, the
    /// tab to its right becomes active, or the one to its left if it was the last.
    pub(crate) fn close(&mut self, id: TabId) -> Vec<SessionId> {
        let Some(index) = self.index_of(id) else {
            return Vec::new();
        };
        let tab = self.list.remove(index);
        if index < self.active || self.active >= self.list.len() {
            self.active = self.active.saturating_sub(1);
        }
        tab.sessions().collect()
    }

    pub(crate) fn active(&self) -> Option<&Tab> {
        self.list.get(self.active)
    }

    pub(crate) fn active_mut(&mut self) -> Option<&mut Tab> {
        self.list.get_mut(self.active)
    }

    /// The focused pane of the active tab; `None` when the active tab is a view.
    pub(crate) fn focused_pane(&self) -> Option<&Pane> {
        self.active().and_then(Tab::focused_pane)
    }

    pub(crate) fn focused_pane_mut(&mut self) -> Option<&mut Pane> {
        self.active_mut().and_then(Tab::focused_pane_mut)
    }

    /// The client pixel of the active tab's focused pane's corner while that pane composes:
    /// where its IME windows are measured from.
    pub(crate) fn composing_origin(&self) -> Option<(i32, i32)> {
        self.focused_pane()
            .filter(|p| p.composition.is_some())
            .map(|p| (p.rect.x, p.rect.y))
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

    /// Focuses the pane `pane` of the terminal tab at `index`; `false` if it has no such pane.
    pub(crate) fn focus(&mut self, index: usize, pane: PaneId) -> bool {
        match self.list.get_mut(index).and_then(Tab::terminal_mut) {
            Some(term) if term.tree.contains(pane) => {
                term.focused = pane;
                true
            }
            _ => false,
        }
    }

    /// The Agent usage tab, if it is open.
    pub(crate) fn usage_tab_mut(&mut self) -> Option<&mut Tab> {
        self.list.iter_mut().find(|tab| tab.usage().is_some())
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

    /// The tab and pane whose session is `session`.
    pub(crate) fn by_session(&self, session: SessionId) -> Option<(TabId, PaneId)> {
        self.list.iter().find_map(|t| {
            t.panes()
                .iter()
                .find(|p| p.session == Some(session))
                .map(|p| (t.id, p.id))
        })
    }

    /// The terminal tab that holds the pane `pane`.
    pub(crate) fn tab_of(&self, pane: PaneId) -> Option<TabId> {
        self.list
            .iter()
            .find(|t| t.panes().iter().any(|p| p.id == pane))
            .map(|t| t.id)
    }

    /// The pane `pane` of the tab `tab`.
    pub(crate) fn pane_mut(&mut self, tab: TabId, pane: PaneId) -> Option<&mut Pane> {
        self.by_id(tab)?.terminal_mut()?.pane_mut(pane)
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

    /// Every pane of every terminal tab.
    pub(crate) fn panes(&self) -> impl Iterator<Item = &Pane> {
        self.list.iter().flat_map(Tab::panes)
    }

    /// Every terminal tab's panes, with the tab's id.
    pub(crate) fn terminals_mut(&mut self) -> impl Iterator<Item = (TabId, &mut TerminalTab)> {
        self.list.iter_mut().filter_map(|t| {
            let id = t.id;
            t.terminal_mut().map(|term| (id, term))
        })
    }

    /// Every pane of every terminal tab, with its tab's id.
    pub(crate) fn panes_mut(&mut self) -> impl Iterator<Item = (TabId, &mut Pane)> {
        self.list.iter_mut().flat_map(|t| {
            let id = t.id;
            let panes: &mut [Pane] = match &mut t.content {
                TabContent::Terminal(term) => &mut term.panes,
                _ => &mut [],
            };
            panes.iter_mut().map(move |p| (id, p))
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
enum StartOutcome {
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
fn start_outcome(tabs: &Tabs, pane: PaneId, closing: bool, exited: Option<bool>) -> StartOutcome {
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

/// What taking a pane out of its tab left to do.
#[derive(Debug)]
pub(crate) struct TakenPane {
    /// The pane's session, once started: the caller closes it.
    pub(crate) session: Option<SessionId>,
    /// The pane had the focus of the active tab: its sibling has it now.
    pub(crate) refocused: bool,
}

/// Takes the pane `pane` out of the terminal tab `tab`, which keeps its other panes; `None`,
/// changing nothing, when it is the tab's only pane (closing it closes the tab) or unknown.
///
/// A press the pane owned (it had the focus of the active tab) ends without a release: the pane
/// and its session are going, so nothing is reported to it, and the buttons go back to the
/// chrome's router. The sibling that takes the focus never got that press.
pub(crate) fn take_pane(
    tabs: &mut Tabs,
    chrome: &mut Chrome,
    tab: TabId,
    pane: PaneId,
) -> Option<TakenPane> {
    let active = tabs.active().is_some_and(|t| t.id == tab);
    let term = tabs.by_id(tab)?.terminal_mut()?;
    let focused = term.focused == pane;
    let removed = term.remove(pane)?;
    let refocused = active && focused;
    if refocused {
        chrome.on_terminal_cancel();
    }
    Some(TakenPane {
        session: removed.session,
        refocused,
    })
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

    /// `SplitAuto` (`dir` is `None`: along the focused pane's longer side), `SplitDown` or
    /// `SplitRight` (E12): splits the active tab's focused pane, and the new pane, which takes
    /// the focus, starts the default shell in the folder the focused pane's shell started in.
    /// Refused, doing nothing, at `MAX_PANES` or when a half would be under the minimum size.
    pub(super) fn split_pane(&mut self, window: &Window, dir: Option<SplitDir>) -> Control {
        let Some(cell) = self.metrics() else {
            return Control::Idle;
        };
        let (area, pad) = (self.chrome.pane_rect(), padding_px(self.dpi));
        let Some(tab) = self.tabs.active().filter(|t| t.is_terminal()).map(|t| t.id) else {
            return Control::Idle;
        };
        let new = self.tabs.next_pane_id();
        let Some(term) = self.tabs.active_mut().and_then(Tab::terminal_mut) else {
            return Control::Idle;
        };
        let Some(from) = term.focused_pane() else {
            return Control::Idle;
        };
        let (from_id, cwd) = (from.id, from.cwd.clone());
        let dir = dir.unwrap_or_else(|| PaneTree::auto_dir(from.rect));
        if !term.split(new, dir, area, cell, pad) {
            debug!(
                tab = tab.0,
                pane = from_id.0,
                panes = term.panes.len(),
                "split refused: no room or the pane limit"
            );
            return Control::Idle;
        }
        let panes = term.panes.len();
        self.relayout(window, self.client);
        let Some(pane) = self.tabs.pane_mut(tab, new) else {
            return Control::Idle;
        };
        // The session is spawned with the grid the layout gave the new pane.
        pane.spawn_grid = pane.screen.grid();
        let grid = pane.spawn_grid;
        let started = spawn_starter(
            &self.shared,
            &self.waker,
            &self.config,
            self.session_config.clone(),
            new,
            grid,
            cwd,
        );
        if let Err(err) = started {
            warn!(error = %err, "pane not opened");
            if let Some(term) = self.tabs.by_id(tab).and_then(Tab::terminal_mut) {
                let _ = term.remove(new);
            }
            self.relayout(window, self.client);
            self.render_visible();
            return self.redraw();
        }
        info!(tab = tab.0, pane = new.0, panes, "pane split");
        self.switch_pane(window, new)
    }

    /// `FocusPane` (`Alt+arrows`, E12): focuses the active tab's pane next to the focused one in
    /// `dir`, if there is one.
    pub(super) fn move_focus(&mut self, window: &Window, dir: FocusDir) -> Control {
        let area = self.chrome.pane_rect();
        let next =
            self.tabs.active().and_then(Tab::terminal).and_then(|t| {
                PaneTree::neighbour(&t.tree.layout(area, SEPARATOR_PX), t.focused, dir)
            });
        match next {
            Some(pane) => self.switch_pane(window, pane),
            None => Control::Idle,
        }
    }

    /// Moves the focus of the active tab to its pane `to` (a split, `Alt+arrows`, a sidebar
    /// row): the old pane gets what it gets on a focus loss, the new one what it gets on
    /// activation. Nothing when `to` is the focused pane or not in the active tab.
    pub(super) fn switch_pane(&mut self, window: &Window, to: PaneId) -> Control {
        let index = self.tabs.active_index();
        let other = self
            .tabs
            .active()
            .and_then(Tab::terminal)
            .is_some_and(|t| t.focused != to && t.tree.contains(to));
        if !other {
            return Control::Idle;
        }
        let left = self.leave_pane(window);
        self.tabs.focus(index, to);
        debug!(pane = to.0, "pane focused");
        merge(left, self.enter_pane(window))
    }

    /// Before the focused pane of the active tab gives the focus to another pane: the buttons
    /// its application saw pressed are released, then it gets a focus-out report (mode 1004,
    /// when it asked for them and the window has the focus); the keys its translators hold
    /// pending and its composition are forgotten.
    fn leave_pane(&mut self, window: &Window) -> Control {
        let releases = match self.tabs.focused_pane_mut() {
            Some(pane) => leave_state(pane, Instant::now()),
            None => Vec::new(),
        };
        self.chrome.on_terminal_cancel();
        let control = self.apply_pointer(window, releases);
        self.clear_composition();
        self.pane_switch_report(false);
        control
    }

    /// The focused pane of the active tab just got the focus from another pane: its bell and
    /// its agent's Done are seen (cleared), it gets a focus-in report (as in
    /// [`Terminal::leave_pane`]) and shows its title, and every pane is rendered again (the old
    /// one may have lost a composition).
    fn enter_pane(&mut self, window: &Window) -> Control {
        if let Some(pane) = self.tabs.focused_pane_mut() {
            enter_state(pane, Instant::now());
        }
        self.pane_switch_report(true);
        self.render_visible();
        self.show_title(window);
        self.redraw()
    }

    /// `CloseTab` (`Ctrl+Shift+W`, E12): closes the focused pane of the active tab. A tab's last
    /// pane (or a view) closes the tab, and the last tab the window.
    pub(super) fn close_focused_pane(&mut self, window: &Window) -> Control {
        let target = self.tabs.active().and_then(|t| {
            let term = t.terminal().filter(|term| term.panes.len() > 1)?;
            Some((t.id, term.focused))
        });
        match target {
            Some((tab, pane)) => self.close_pane(window, tab, pane),
            None => self.close_active_tab(window),
        }
    }

    /// Closes the pane `pane` of the tab `tab` and its session: its sibling takes its place
    /// and, if it had the focus, the focus. A tab's last pane closes the tab (see
    /// [`Terminal::remove_tab`]).
    pub(super) fn close_pane(&mut self, window: &Window, tab: TabId, pane: PaneId) -> Control {
        let active = self.tabs.active().is_some_and(|t| t.id == tab);
        if active && self.tabs.focused_pane().is_some_and(|p| p.id == pane) {
            self.clear_composition();
        }
        let Some(taken) = take_pane(&mut self.tabs, &mut self.chrome, tab, pane) else {
            return self.remove_tab(window, tab);
        };
        if let Some(session) = taken.session {
            self.close_session(session);
        }
        let panes = self.tabs.get(tab).map_or(0, |t| t.panes().len());
        info!(tab = tab.0, pane = pane.0, panes, "pane closed");
        if self.closing {
            return Control::Idle;
        }
        // The sibling grows into the room.
        self.relayout(window, self.client);
        if !active {
            // Its sidebar row is gone.
            return self.redraw();
        }
        if taken.refocused {
            return self.enter_pane(window);
        }
        self.render_visible();
        self.redraw()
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

    /// Activates the tab at `index` and, if `pane` is another pane of it, focuses that pane (a
    /// sidebar row): within the active tab as any focus move (`Terminal::switch_pane`).
    pub(super) fn show_pane(
        &mut self,
        window: &Window,
        index: usize,
        pane: Option<PaneId>,
    ) -> Control {
        let term = self.tabs.iter().nth(index).and_then(Tab::terminal);
        let other = pane.filter(|&p| term.is_some_and(|t| t.focused != p && t.tree.contains(p)));
        let Some(pane) = other else {
            return self.show_tab(window, index);
        };
        if index == self.tabs.active_index() {
            return self.switch_pane(window, pane);
        }
        let left = self.leave_active(window);
        self.tabs.activate(index);
        self.tabs.focus(index, pane);
        merge(left, self.enter_active(window))
    }

    /// Before the active tab stops being active: its focused pane's pointer press is cancelled
    /// (releasing the buttons the application saw pressed) and its composition is cleared; a
    /// view forgets its hover and press.
    fn leave_active(&mut self, window: &Window) -> Control {
        let releases = match self.tabs.focused_pane_mut() {
            Some(pane) => pane.pointer.cancel(),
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

    /// The tab just activated: the chrome laid out again (the tab count may have changed), every
    /// pane of the tab rendered, its focused pane's bell cleared and its title shown. A terminal
    /// tab becomes the one whose folder the next New session starts in, and its focused pane's
    /// agent Done is seen (cleared).
    fn enter_active(&mut self, window: &Window) -> Control {
        self.relayout(window, self.client);
        if let Some(tab) = self.tabs.active_mut() {
            let id = tab.id;
            if let Some(pane) = tab.focused_pane_mut() {
                pane.bell = false;
                pane.agent.on_activate(Instant::now());
                self.last_shell_tab = Some(id);
            }
        }
        self.render_visible();
        self.show_title(window);
        self.refresh_usage();
        self.redraw()
    }

    /// Removes the tab `id` and closes the sessions of all its panes; activates its neighbour if
    /// it was active. `Exit` when it was the last tab.
    pub(super) fn remove_tab(&mut self, window: &Window, id: TabId) -> Control {
        let was_active = self.tabs.active().is_some_and(|tab| tab.id == id);
        let mut control = Control::Idle;
        if was_active && !self.closing {
            control = self.leave_active(window);
        }
        let Some(index) = self.tabs.index_of(id) else {
            return control;
        };
        for session in self.tabs.close(id) {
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

    /// A starter thread delivered `result` for the pane `pane`.
    pub(super) fn on_started(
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

#[cfg(test)]
pub(crate) mod tests {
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

    /// The focused pane of the tab `tab`.
    fn pane(tabs: &Tabs, tab: TabId) -> PaneId {
        tabs.get(tab).unwrap().focused_pane_id().unwrap()
    }

    #[test]
    fn closing_active_tab_activates_right_neighbour() {
        let (mut tabs, [a, b, c]) = three();
        assert!(tabs.activate(1));
        assert_eq!(active(&tabs), b);
        assert!(tabs.close(b).is_empty(), "b never had a session");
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
        assert!(tabs.close(c).is_empty(), "already closed");
        assert_eq!(tabs.len(), 1);
    }

    #[test]
    fn close_returns_the_session() {
        let (mut tabs, [a, ..]) = three();
        tabs.by_id(a).unwrap().focused_pane_mut().unwrap().session = Some(SessionId(7));
        assert!(tabs.by_session(SessionId(7)).is_some());
        assert_eq!(tabs.close(a), [SessionId(7)]);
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

    /// Cells of 8 x 16 pixels.
    fn cell() -> CellMetrics {
        CellMetrics {
            width_px: 8.0,
            height_px: 16.0,
            baseline_px: 12.0,
            underline_y_px: 13.0,
            underline_h_px: 1.0,
            strike_y_px: 8.0,
        }
    }

    fn area(w: i32, h: i32) -> RectPx {
        RectPx { x: 0, y: 0, w, h }
    }

    /// Splits the focused pane of the terminal tab `tab` (no session) and returns the new pane.
    pub(crate) fn add_pane(tabs: &mut Tabs, tab: TabId) -> PaneId {
        let id = tabs.next_pane_id();
        let term = tabs.by_id(tab).unwrap().terminal_mut().unwrap();
        // Wide enough for eight halvings of the same pane.
        assert!(term.split(id, SplitDir::Right, area(100_000, 4000), cell(), 10.0));
        id
    }

    #[test]
    fn a_split_keeps_the_tree_and_the_panes_in_step() {
        let (mut tabs, [a, b, _]) = three();
        let first = pane(&tabs, a);
        let second = add_pane(&mut tabs, a);
        let term = tabs.get(a).unwrap().terminal().unwrap();
        assert_eq!(term.tree.leaves(), [first, second]);
        assert_eq!(term.panes.len(), 2);
        assert_eq!(term.focused, first, "a split does not move the focus");
        // 350 px: a 174 px half holds 21 cells of 8 px, but only 19 inside the 10 px padding.
        let id = tabs.next_pane_id();
        let small = tabs.by_id(b).unwrap().terminal_mut().unwrap();
        assert!(!small.split(id, SplitDir::Right, area(350, 600), cell(), 10.0));
        // 5 rows of 16 px plus the padding: 100 px per half and the separator.
        assert!(!small.split(id, SplitDir::Down, area(600, 200), cell(), 10.0));
        assert_eq!((small.tree.len(), small.panes.len()), (1, 1));
        assert!(small.split(id, SplitDir::Down, area(600, 201), cell(), 10.0));
        assert_eq!((small.tree.len(), small.panes.len()), (2, 1 + 1));
        // At most eight panes.
        for _ in 2..dolf_ui::MAX_PANES {
            let _ = add_pane(&mut tabs, a);
        }
        let id = tabs.next_pane_id();
        let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
        assert!(!term.split(id, SplitDir::Down, area(4000, 4000), cell(), 10.0));
        assert_eq!(term.panes.len(), dolf_ui::MAX_PANES);
        // Removing keeps them in step; the focus moves only off a removed focused pane.
        let removed = term.remove(second).unwrap();
        assert_eq!(removed.id, second);
        assert_eq!(term.focused, first);
        assert_eq!(term.panes.len(), term.tree.len());
        assert!(term.pane(second).is_none() && !term.tree.contains(second));
    }

    #[test]
    fn removing_the_focused_pane_focuses_its_sibling() {
        let (mut tabs, [a, ..]) = three();
        let first = pane(&tabs, a);
        let second = add_pane(&mut tabs, a);
        assert!(tabs.focus(0, second));
        let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
        assert_eq!(term.remove(second).map(|p| p.id), Some(second));
        assert_eq!(term.focused, first);
        assert!(term.remove(first).is_none(), "the last pane stays");
        assert!(term.remove(PaneId(999)).is_none());
        assert_eq!((term.tree.len(), term.panes.len()), (1, 1));
    }

    #[test]
    fn closing_a_pane_mid_drag_cancels_cleanly() {
        use dolf_term::Side;
        use dolf_ui::{CellHit, PointerContext};
        use dolf_window::{KeyMods, MouseButton};

        let (mut tabs, [a, ..]) = three();
        let first = pane(&tabs, a);
        let second = add_pane(&mut tabs, a);
        assert!(tabs.focus(0, second));
        let mut chrome = Chrome::new();
        // A press in the focused pane: the button is the terminal's, which starts a selection.
        assert!(chrome.on_down(MouseButton::Left, true, None).terminal);
        let ctx = PointerContext {
            modes: dolf_term::MouseModes::default(),
            has_selection: false,
            rows: 24,
        };
        let at = CellHit {
            row: 0,
            col: 0,
            side: Side::Left,
        };
        let pointer = &mut tabs.focused_pane_mut().unwrap().pointer;
        let started = pointer.on_down(MouseButton::Left, at, KeyMods::default(), 1, &ctx);
        assert_eq!(started.len(), 1, "a selection starts");
        assert!(chrome.terminal_held());
        // The pane closes with the button still down.
        let taken = take_pane(&mut tabs, &mut chrome, a, second).unwrap();
        assert!(taken.refocused);
        assert_eq!(tabs.focused_pane().unwrap().id, first);
        assert!(!chrome.terminal_held(), "the button is the router's again");
        assert!(
            tabs.focused_pane_mut().unwrap().pointer.cancel().is_empty(),
            "the sibling holds no press"
        );
        // The release of the cancelled press reaches no terminal.
        assert!(!chrome.on_up(MouseButton::Left, true, None).terminal);
        // The last pane is never taken out: closing it closes the tab.
        assert!(take_pane(&mut tabs, &mut chrome, a, first).is_none());
        assert_eq!(tabs.get(a).unwrap().panes().len(), 1);
    }

    fn pane_ids(tabs: &Tabs, tab: TabId) -> Vec<PaneId> {
        tabs.get(tab).unwrap().terminal().unwrap().tree.leaves()
    }

    #[test]
    fn by_session_finds_the_pane() {
        let (mut tabs, [_, b, _]) = three();
        assert!(tabs.activate(1));
        let pane = tabs.focused_pane().unwrap().id;
        assert_eq!(pane_ids(&tabs, b), [pane]);
        assert_eq!(tabs.by_session(SessionId(4)), None, "not started yet");
        tabs.focused_pane_mut().unwrap().session = Some(SessionId(4));
        assert_eq!(tabs.by_session(SessionId(4)), Some((b, pane)));
        assert!(tabs.pane_mut(b, pane).is_some());
        assert!(tabs.pane_mut(b, PaneId(999)).is_none());
    }

    #[test]
    fn close_returns_every_leaf_session() {
        let (mut tabs, [a, b, _]) = three();
        let _ = add_pane(&mut tabs, a);
        let _ = add_pane(&mut tabs, a);
        let panes = pane_ids(&tabs, a);
        assert_eq!(panes.len(), 3);
        for (i, &pane) in panes.iter().enumerate() {
            tabs.pane_mut(a, pane).unwrap().session = Some(SessionId(10 + i as u64));
        }
        tabs.by_id(b).unwrap().focused_pane_mut().unwrap().session = Some(SessionId(20));
        let mut closed = tabs.close(a);
        closed.sort_unstable();
        assert_eq!(closed, [SessionId(10), SessionId(11), SessionId(12)]);
        assert_eq!(tabs.panes_mut().count(), 2, "the other tabs' panes remain");
        assert_eq!(tabs.by_session(SessionId(20)).map(|(t, _)| t), Some(b));
    }

    #[test]
    fn the_tab_shows_its_focused_pane() {
        let (mut tabs, [a, b, _]) = three();
        let first = pane(&tabs, a);
        let second = add_pane(&mut tabs, a);
        tabs.pane_mut(a, first).unwrap().title = "left".into();
        tabs.pane_mut(a, second).unwrap().title = "right".into();
        tabs.pane_mut(a, second).unwrap().bell = true;
        assert_eq!(tabs.get(a).unwrap().title(), "left");
        assert!(!tabs.get(a).unwrap().bell());
        assert!(tabs.focus(0, second));
        assert_eq!(tabs.get(a).unwrap().title(), "right");
        assert!(tabs.get(a).unwrap().bell());
        // A pane of another tab, or no tab at all, changes nothing.
        assert!(!tabs.focus(0, pane(&tabs, b)));
        assert!(!tabs.focus(7, second));
        assert_eq!(tabs.get(a).unwrap().focused_pane_id(), Some(second));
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

    /// A tab of two panes side by side in `space`, the second focused: (tabs, tab, left, right).
    fn side_by_side(space: RectPx) -> (Tabs, TabId, PaneId, PaneId) {
        let (mut tabs, [a, ..]) = three();
        let first = pane(&tabs, a);
        let second = add_pane(&mut tabs, a);
        assert!(tabs.focus(0, second));
        tabs.by_id(a).unwrap().terminal_mut().unwrap().place(space);
        (tabs, a, first, second)
    }

    #[test]
    fn a_press_finds_the_pane_or_the_separator_under_it() {
        use super::super::input::{Under, under_pointer};
        let space = area(800, 600);
        let (tabs, a, left, right) = side_by_side(space);
        let term = tabs.get(a).unwrap().terminal().unwrap();
        let sep = term.tree.layout(space, SEPARATOR_PX).separators[0];
        let x = sep.rect.x;
        // The grab zone of 6 px: 3 px either side of the 1 px line.
        for p in [x - 3, x, x + 3] {
            assert_eq!(
                under_pointer(term, space, (p, 300), 6),
                Some(Under::Separator(sep)),
                "{p}"
            );
        }
        assert_eq!(
            under_pointer(term, space, (x - 4, 300), 6),
            Some(Under::Pane(left))
        );
        assert_eq!(
            under_pointer(term, space, (x + 4, 300), 6),
            Some(Under::Pane(right))
        );
        assert_eq!(under_pointer(term, space, (900, 300), 6), None);
    }

    #[test]
    fn the_resize_zone_is_the_grab_zone() {
        use super::super::input::{Under, grab_zone, under_pointer};
        let space = area(800, 600);
        let (tabs, a, ..) = side_by_side(space);
        let term = tabs.get(a).unwrap().terminal().unwrap();
        let sep = term.tree.layout(space, SEPARATOR_PX).separators[0];
        // 6 DIP at 100 %, 125 % and 150 %.
        for grab in [6, 8, 9] {
            let zone = grab_zone(&sep, grab);
            for x in sep.rect.x - 6..=sep.rect.x + 6 {
                let on = matches!(
                    under_pointer(term, space, (x, 300), grab),
                    Some(Under::Separator(_))
                );
                assert_eq!(zone.contains((x, 300)), on, "grab {grab}, x {x}");
            }
        }
    }

    #[test]
    fn wheel_scrolls_the_pane_under_the_pointer() {
        use super::super::input::wheel_target;
        use dolf_term::Side;
        use dolf_ui::{CellHit, PointerAction, PointerContext};
        use dolf_window::KeyMods;
        let space = area(800, 600);
        let (mut tabs, a, left, right) = side_by_side(space);
        let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
        // Over the left pane, which has no focus: the wheel is the left pane's.
        let target = wheel_target(term, space, (200, 300), 6);
        assert_eq!(target, Some(left));
        let ctx = PointerContext {
            modes: dolf_term::MouseModes::default(),
            has_selection: false,
            rows: 24,
        };
        let at = CellHit {
            row: 5,
            col: 5,
            side: Side::Left,
        };
        let pointer = &mut term.pane_mut(left).unwrap().pointer;
        let actions = pointer.on_wheel(120, at, KeyMods::default(), &ctx);
        assert!(
            matches!(actions.as_slice(), [PointerAction::Scroll(_)]),
            "{actions:?}"
        );
        assert_eq!(term.focused, right, "the wheel moves no focus");
        // Over the right pane, and over the separator, the focused pane's.
        assert_eq!(wheel_target(term, space, (700, 300), 6), Some(right));
        let sep = term.tree.layout(space, SEPARATOR_PX).separators[0].rect;
        assert_eq!(wheel_target(term, space, (sep.x, 300), 6), Some(right));
    }

    #[test]
    fn a_separator_drag_stops_at_the_padded_minimum() {
        let space = area(800, 600);
        let (tabs, a, left, right) = side_by_side(space);
        let term = tabs.get(a).unwrap().terminal().unwrap();
        let sep = term.tree.layout(space, SEPARATOR_PX).separators[0];
        let rect = |t: &PaneTree, id: PaneId| {
            t.layout(space, SEPARATOR_PX)
                .panes
                .iter()
                .find(|(p, _)| *p == id)
                .unwrap()
                .1
        };
        let cols = |r: RectPx| grid_for(rect_size(r), cell(), 10.0).unwrap().cols;
        // A small move follows the pointer.
        let tree = dragged_tree(term, &sep, sep.rect.x + 16, space, cell(), 10.0).unwrap();
        assert!((rect(&tree, left).w - (sep.rect.x + 16)).abs() <= 1);
        // Far to the right: the right pane keeps 20 columns inside its padding (180 px), not
        // the 160 px of 20 bare cells the tree alone allows.
        let tree = dragged_tree(term, &sep, 790, space, cell(), 10.0).unwrap();
        assert_eq!(cols(rect(&tree, right)), MIN_COLS);
        assert!(rect(&tree, right).w <= 181, "{:?}", rect(&tree, right));
        // Far to the left, the left pane.
        let tree = dragged_tree(term, &sep, 5, space, cell(), 10.0).unwrap();
        assert_eq!(cols(rect(&tree, left)), MIN_COLS);
        // Where it already is, or with a split that is gone, nothing moves.
        assert!(dragged_tree(term, &sep, sep.rect.x, space, cell(), 10.0).is_none());
        let stale = dolf_ui::Separator {
            between: (right, left),
            ..sep
        };
        assert!(dragged_tree(term, &stale, 400, space, cell(), 10.0).is_none());
    }

    #[test]
    fn a_composing_pane_that_moves_needs_its_ime_window_moved() {
        let space = area(800, 600);
        let (mut tabs, a, _, right) = side_by_side(space);
        // Not composing: nothing to move, wherever the pane is.
        assert_eq!(tabs.composing_origin(), None);
        tabs.pane_mut(a, right).unwrap().composition = Some(Composition {
            text: "x".into(),
            cursor: 1,
        });
        let before = tabs.composing_origin();
        assert!(before.is_some());
        // A relayout that leaves the pane where it is moves no IME window.
        tabs.by_id(a).unwrap().terminal_mut().unwrap().place(space);
        assert!(!ime_moved(before, tabs.composing_origin()));
        // The separator on its left is dragged: the pane's corner moves, its cell does not.
        let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
        let sep = term.tree.layout(space, SEPARATOR_PX).separators[0];
        term.tree = dragged_tree(term, &sep, sep.rect.x - 40, space, cell(), 10.0).unwrap();
        term.place(space);
        assert!(ime_moved(before, tabs.composing_origin()));
        // The composition ended: nothing to move.
        tabs.pane_mut(a, right).unwrap().composition = None;
        assert!(!ime_moved(before, tabs.composing_origin()));
    }

    #[test]
    fn mouse_reports_count_the_cells_of_their_own_pane() {
        use super::super::input::pane_hit;
        use dolf_term::{MouseModes, MouseTracking};
        use dolf_ui::{PointerAction, PointerContext};
        use dolf_window::{KeyMods, MouseButton};
        let space = area(800, 600);
        let (mut tabs, a, left, right) = side_by_side(space);
        let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
        for id in [left, right] {
            let pane = term.pane_mut(id).unwrap();
            let _ = pane.screen.on_layout(rect_size(pane.rect), cell(), 96);
        }
        let r = term.pane(right).unwrap().rect;
        assert!(r.x > 300, "{r:?}");
        // Column 3, row 2 of the right pane: from its own corner plus the 10 px padding.
        let p = (r.x + 10 + 3 * 8 + 1, r.y + 10 + 2 * 16 + 1);
        let at = pane_hit(term, right, p, cell(), 10.0).unwrap();
        assert_eq!((at.row, at.col), (2, 3));
        // The same point, held by the left pane (a press that went on over the right one), is
        // clamped to the left pane's last column.
        let cols = term.pane(left).unwrap().screen.grid().cols;
        let held = pane_hit(term, left, p, cell(), 10.0).unwrap();
        assert_eq!((held.row, held.col), (2, cols - 1));
        let reporting = PointerContext {
            modes: MouseModes {
                tracking: MouseTracking::Click,
                ..MouseModes::default()
            },
            has_selection: false,
            rows: 24,
        };
        let pointer = &mut term.pane_mut(right).unwrap().pointer;
        let pressed = pointer.on_down(MouseButton::Left, at, KeyMods::default(), 1, &reporting);
        let [PointerAction::Report(report)] = pressed.as_slice() else {
            panic!("{pressed:?}");
        };
        assert_eq!((report.row, report.col), (2, 3));
    }

    #[test]
    fn a_pane_switch_resets_the_old_pane_and_activates_the_new_one() {
        use super::super::input::switch_report;
        use dolf_term::{MouseModes, MouseTracking, Side};
        use dolf_ui::{CellHit, PointerAction, PointerContext};
        use dolf_window::{KeyMods, MouseButton};
        let (mut tabs, a, left, right) = side_by_side(area(800, 600));
        let now = Instant::now();
        // The left pane rang the bell in the background, and the right one's application saw a
        // button go down.
        tabs.pane_mut(a, left).unwrap().bell = true;
        let reporting = PointerContext {
            modes: MouseModes {
                tracking: MouseTracking::Click,
                ..MouseModes::default()
            },
            has_selection: false,
            rows: 24,
        };
        let at = CellHit {
            row: 1,
            col: 1,
            side: Side::Left,
        };
        let pressed = tabs.pane_mut(a, right).unwrap().pointer.on_down(
            MouseButton::Left,
            at,
            KeyMods::default(),
            1,
            &reporting,
        );
        assert!(matches!(pressed.as_slice(), [PointerAction::Report(_)]));
        // Leaving the right pane releases that button to its application.
        let releases = leave_state(tabs.pane_mut(a, right).unwrap(), now);
        assert!(
            matches!(releases.as_slice(), [PointerAction::Report(_)]),
            "{releases:?}"
        );
        assert!(tabs.focus(0, left));
        enter_state(tabs.pane_mut(a, left).unwrap(), now);
        assert!(!tabs.pane_mut(a, left).unwrap().bell, "the bell is seen");
        // Mode 1004: a focus-out to the old pane and a focus-in to the new one, only while the
        // window has the focus and the application asked for them.
        let on = MouseModes {
            focus_events: true,
            ..MouseModes::default()
        };
        assert_eq!(switch_report(true, false, on), Some(&b"\x1b[O"[..]));
        assert_eq!(switch_report(true, true, on), Some(&b"\x1b[I"[..]));
        assert_eq!(switch_report(false, true, on), None);
        assert_eq!(switch_report(true, true, MouseModes::default()), None);
    }
}
