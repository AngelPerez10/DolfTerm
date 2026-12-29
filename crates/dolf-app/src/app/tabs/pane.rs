//! A pane: its session, its place and what it was last told.

use std::path::PathBuf;
use std::time::Instant;

use dolf_session::{Session, SessionId};
use dolf_term::{GridSize, KeyEvent, ShellReport};
use dolf_ui::{Composition, PaneId, PointerAction, PointerController, TerminalPane};
use dolf_window::{KeyInput, RectPx, wheel_scroll_lines};

use super::starter::folder_name;
use super::unread::Unread;
use crate::app::agents::{AgentTrack, InputKind};
use crate::app::input::Keyboard;
use crate::app::project::PaneProject;
use crate::app::views::{NewSessionState, VK_RETURN};

/// Whether a relayout that took the composing pane's corner from `before` to `after` (both
/// [`Tabs::composing_origin`]) must move the IME windows: the composition's cell may be the
/// same while the pane moved (a separator drag, a neighbour closing, the sidebar toggling).
pub(crate) fn ime_moved(before: Option<(i32, i32)>, after: Option<(i32, i32)>) -> bool {
    after.is_some() && after != before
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

/// One pane of a terminal tab: its grid, its input state and (once its starter thread
/// delivered it) its session.
#[derive(Debug)]
pub(crate) struct Pane {
    pub(crate) id: PaneId,
    /// Where its header and its content lie in the client area, in pixels, from the last layout
    /// it was seen in.
    pub(crate) header: RectPx,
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
            header: RectPx::default(),
            rect: RectPx::default(),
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
