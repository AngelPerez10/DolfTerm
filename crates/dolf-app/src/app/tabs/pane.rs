//! A pane: its session, its place and what it was last told.

use std::path::PathBuf;
use std::time::Instant;

use dolf_render::CellMetrics;
use dolf_session::{Session, SessionId};
use dolf_term::{GridSize, KeyEvent, ShellReport};
use dolf_ui::chrome::sidebar::quota::{Meters, PANE_HEIGHT, PANE_WIDTH, PaneUsage};
use dolf_ui::{
    Composition, MIN_COLS, MIN_ROWS, PaneId, PaneTree, PointerAction, PointerController, Separator,
    TerminalPane, grid_for,
};
use dolf_window::{KeyInput, RectPx, wheel_scroll_lines};

use super::SEPARATOR_PX;
use super::starter::folder_name;
use super::tab::TerminalTab;
use super::unread::Unread;
use crate::app::agents::{AgentTrack, InputKind};
use crate::app::input::Keyboard;
use crate::app::project::PaneProject;
use crate::app::views::{NewSessionState, VK_RETURN};

/// The cell size in whole pixels, rounded up: what [`PaneTree`] checks its minimum with.
pub(super) fn whole_cell(cell: CellMetrics) -> (u32, u32) {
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
    /// Outside the PTY clip. Pointer presses on it never reach the application.
    pub(crate) usage_strip: Option<(RectPx, PaneUsage)>,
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
    /// How many characters the user has typed here: a screen reader says each one, so it is not
    /// told again when they appear.
    pub(crate) typed: u64,
    /// And how many keys, whatever they do.
    pub(crate) keys: u64,
    /// Keys typed before the session existed.
    pub(crate) pending_keys: Vec<KeyEvent>,
    /// The shell's program name without extension (`cmd`, `pwsh`); empty until started.
    pub(crate) shell_name: String,
    /// The last component of the folder the shell is in; empty until started. Never logged
    /// (S17).
    pub(crate) folder: String,
    /// The folder the shell is in: where it started, until it says another (`None` until
    /// started, or when it inherited the app's). Never logged.
    pub(crate) cwd: Option<PathBuf>,
    /// What is known of the project of that folder.
    pub(crate) project: PaneProject,
    /// Output arrived while the pane was in the background: its frame is rendered again when
    /// it is shown.
    pub(crate) dirty: bool,
    /// The grid the session is spawned with (the pane's grid when it opened).
    pub(crate) spawn_grid: GridSize,
    /// The agent running in the session and what it is doing, for the sidebar.
    pub(crate) agent: AgentTrack,
    /// The New session that asked for an agent, until it starts: if it does not, what the user
    /// wrote is there.
    pub(crate) asked: Option<Box<NewSessionState>>,
    /// New session launched an agent here, and the user has not seen it yet.
    pub(crate) unread: Option<Unread>,
}

impl Pane {
    pub(super) fn new(id: PaneId, grid: GridSize) -> Pane {
        Pane {
            id,
            rect: RectPx::default(),
            usage_strip: None,
            title: String::new(),
            changed_at: Instant::now(),
            bell: false,
            session: None,
            screen: TerminalPane::new(grid),
            keyboard: Keyboard::default(),
            pointer: PointerController::new(wheel_scroll_lines()),
            composition: None,
            typed: 0,
            keys: 0,
            pending_keys: Vec::new(),
            shell_name: String::new(),
            folder: String::new(),
            cwd: None,
            project: PaneProject::default(),
            dirty: false,
            spawn_grid: grid,
            agent: AgentTrack::default(),
            asked: None,
            unread: None,
        }
    }

    /// Called immediately after placement, before the grid and the PTY are resized.
    /// Hide the strip first if a small split needs the space for its minimum grid.
    pub(crate) fn reserve_usage(
        &mut self,
        meters: &Meters,
        now: i64,
        single: bool,
        cell: CellMetrics,
        dpi: u32,
    ) {
        self.usage_strip = None;
        let display = match self.agent.agent() {
            Some(i) => {
                let Some(&(_, logo)) = dolf_ui::AGENTS.get(i) else {
                    return;
                };
                if !meters.has_usage(logo, now) {
                    return;
                }
                PaneUsage::Agent(logo)
            }
            None if single && meters.has_plan(now) => PaneUsage::Plan,
            None => return,
        };
        let px = |dip: u32| {
            i32::try_from((dip.saturating_mul(dpi).saturating_add(48)) / 96).unwrap_or(i32::MAX)
        };
        let h = px(PANE_HEIGHT);
        if self.rect.w < px(u32::from(PANE_WIDTH)) || self.rect.h <= h || h <= 0 {
            return;
        }
        let content = RectPx {
            h: self.rect.h - h,
            ..self.rect
        };
        let grid = grid_for(rect_size(content), cell, dolf_ui::padding_px(dpi));
        if !grid.is_some_and(|g| g.rows >= MIN_ROWS && g.cols >= MIN_COLS) {
            return;
        }
        let strip = RectPx {
            y: content.y.saturating_add(content.h),
            h,
            ..self.rect
        };
        self.usage_strip = Some((strip, display));
        self.rect = content;
    }

    /// Whether `key`, pressed `now`, is an Enter that the agent must not get (see [`Unread`]).
    pub(crate) fn is_launch_again(&mut self, key: &KeyInput, now: Instant) -> bool {
        self.unread = self.unread.filter(|unread| unread.lasts(now));
        key.vk == VK_RETURN && self.unread.is_some()
    }

    /// Takes what `session` reported before the pane had it, whose events went nowhere: while it
    /// is not taken, no other event of its kind comes. An application copy from before the pane
    /// existed is dropped.
    pub(crate) fn catch_up(&mut self, session: &Session, now: Instant) {
        let _ = session.take_clipboard();
        if let Some(progress) = session.take_progress() {
            self.agent.on_progress(progress, now);
        }
        if let Some(report) = session.take_shell() {
            self.on_shell(report);
        }
        // Reading the terminal acknowledges its output, its title and its bell.
        let title = session.with_terminal(|t| t.title().map(str::to_owned));
        self.title = title.unwrap_or_default();
        self.dirty = true;
        self.changed_at = now;
    }

    /// The shell reported; `true` if it is in another folder.
    pub(crate) fn on_shell(&mut self, report: ShellReport) -> bool {
        // With each prompt: the command before it may have changed the project.
        self.project.touch();
        let Some(folder) = report.folder.filter(|dir| self.cwd.as_ref() != Some(dir)) else {
            return false;
        };
        self.folder = folder_name(Some(&folder));
        self.project.enter(&folder);
        self.cwd = Some(folder);
        true
    }
}
