//! The window app: one window with terminal tabs, the active one drawn by the GPU grid
//! renderer (the tabs themselves are in [`tabs`]).
//!
//! Threads (ARCHITECTURE.md §5.2, spec §5.2):
//! - the UI thread owns the window, the renderer and the tabs, and blocks at idle;
//! - a starter thread per tab resolves the shell and spawns the session (the first one while
//!   the UI thread creates the GPU objects), then wakes the UI;
//! - a forwarder thread moves the events of every session from their one channel to a queue
//!   and wakes the UI, which routes each to its tab by session id;
//! - closing a tab closes its session on a thread of its own; closing the window runs the
//!   bounded `SessionManager::close_all` on a closer thread;
//! - the `dolf-procs` worker ([`procs`]) looks for the agent under each session's shell when the
//!   session shows activity, and the `dolf-deadline` thread ([`deadline`]) wakes the UI once at
//!   the next deadline: an agent's (the calm, the check after it, the spinner's next frame), a
//!   tooltip's or the search bar's next search. With nothing to wait for both block;
//! - the `dolf-search` worker ([`search`]) looks for the search bar's text in a session's history.
//!   It starts with the first search and blocks when there is none.
//!
//! The session manager lives in [`Shared`], outside the UI thread's stack, so that `main` can
//! close every session even after a panic in the UI thread (security rule S7).

mod displays;
mod events;
mod frame;
mod gfx;
mod shared;
mod startup;
mod test_host;
mod wake;

use std::cell::Cell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Instant;

use dolf_config::Config;
use dolf_config::state::State;
use dolf_render::{CellMetrics, FontSpec, TextSystem};
use dolf_session::{SessionEvent, SessionId};
use dolf_term::{GridSize, TerminalConfig};
use dolf_ui::padding_px;
use dolf_window::{Control, Waker, Window};
use tracing::debug;

use crate::host::Host;
use crate::metrics::Recorder;
use agents::InputKind;
use chrome::Chrome;
use deadline::Deadlines;
use fields::Fields;
use frame::{merge, rect_origin};
use gfx::Gfx;
use procs::ProcWorker;
use search::{SearchBar, SearchWorker};
use tabs::{Pane, Tab, TabId, Tabs};
use tooltip::Tooltip;

pub(crate) use shared::Shared;
use shared::{lock, seen, with_session};
pub(crate) use startup::{Fatal, StartError, run};
use startup::{thread_error, window_title};
use wake::exit_kind;

mod access;

mod agents;

mod chrome;

mod deadline;

mod fields;

mod header;

mod input;

mod procs;

mod project;

mod search;

mod tabs;

mod tooltip;

mod usage;

mod views;

/// Grid used when the font metrics are not available yet.
const FALLBACK_GRID: (u16, u16) = (80, 24);

/// The UI-thread state of the app.
// The flags are independent window states, not a hidden enum.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug)]
struct Terminal {
    shared: Arc<Shared>,
    waker: Waker,
    text: TextSystem,
    /// `None` after a device loss until the recreation succeeds.
    gfx: Option<Gfx>,
    /// The terminal tabs; the active one fills the pane and gets the input.
    tabs: Tabs,
    /// The title bar and the sidebar around the pane.
    chrome: Chrome,
    /// The cell (`row`, `col`) where the active tab's composition is drawn, once rendered.
    ime_anchor: Option<(u16, u16)>,
    /// The IME windows must be moved to `ime_anchor` (done on the next frame).
    ime_area_due: bool,
    /// The clipboard and the dialogs.
    host: Box<dyn Host>,
    /// What every new tab's starter needs.
    config: Config,
    session_config: TerminalConfig,
    /// `"DolfTerm.TestCommand"` runs tab commands (see [`test_commands`]).
    test_commands: bool,
    /// The grid of the first tab, before any layout (used when no tab is active).
    spawn_grid: GridSize,
    /// The client area of the last layout, in pixels.
    client: (u32, u32),
    /// Reused buffer for the session events taken from [`Shared::events`].
    inbox: VecDeque<SessionEvent>,
    dpi: u32,
    focused: bool,
    minimized: bool,
    closing: bool,
    /// How many times the tree of assistive technology was built: none until a client asks.
    access_builds: Cell<u64>,
    /// Something changed since the last presented frame.
    needs_frame: bool,
    /// Graphics recoveries since the last successful present.
    recoveries: u32,
    /// The drivers of the displays of other graphics adapters.
    other_drivers: displays::OtherDisplays,
    /// A frame-latency wait succeeded for a frame that has not been presented yet (see
    /// `frame`); the next frame is drawn without waiting.
    frame_token: bool,
    fatal: Option<Fatal>,
    /// `--metrics-dir` only: the measurement contract of `dolf-uibench` (see [`crate::metrics`]).
    metrics: Option<Recorder>,
    /// The terminal tab that was active last: a new New session starts in its folder.
    last_shell_tab: Option<TabId>,
    /// `state.toml` as loaded and updated; saved by the `dolf-state` writer.
    state: State,
    /// Where `state.toml` is saved; `None` without a data folder.
    state_path: Option<PathBuf>,
    /// The `dolf-state` writer, started on the first save.
    state_tx: Option<Sender<State>>,
    /// The keys that are down and where each went down: its repeats and its release reach no other
    /// place.
    held_keys: input::HeldKeys,
    /// Whose the characters of the last key-down are.
    text_gate: input::TextGate,
    /// The separator being dragged, if any (E12).
    separator_drag: Option<input::SeparatorDrag>,
    /// The tab that is pressed, maybe to move it (E18).
    tab_drag: Option<input::TabDrag>,
    /// The pointer over the headers of the panes (E17).
    header: input::HeaderPointer,
    /// The text fields: which one has the focus, and the sidebar's search.
    fields: Fields,
    /// The search bar of the focused pane, while it is open.
    search: Option<SearchBar>,
    /// The `dolf-search` worker, started on the first search.
    search_worker: Option<SearchWorker>,
    /// The tooltip of the button under the pointer.
    tooltip: Tooltip,
    /// The `dolf-procs` worker: which agent runs under each session's shell.
    procs: ProcWorker,
    /// The `dolf-deadline` thread: wakes the UI at `deadline_set`.
    deadlines: Deadlines,
    /// The deadline last given to `deadlines` (None: it waits for nothing).
    deadline_set: Option<Instant>,
    /// When the spinner of the Working rows last moved, and how many frames it has moved.
    spinner_at: Instant,
    spinner_frames: u64,
    /// The readings of the project of each pane, for its header.
    projects: project::Projects,
    /// The readings of the agents' logs, for Agent usage.
    usage: usage::Reader,
    /// Debug builds only (`--dev-usage-fixture`, S24): Agent usage shows the sample data.
    #[cfg(debug_assertions)]
    usage_fixture: bool,
    /// Debug builds only (`--test-host-dir`): where test command 5 writes the sidebar rows.
    #[cfg(debug_assertions)]
    rows_dir: Option<PathBuf>,
}

impl Terminal {
    fn metrics(&self) -> Option<CellMetrics> {
        match &self.gfx {
            Some(gfx) => Some(gfx.renderer.metrics()),
            None => self.text.cell_metrics(&FontSpec::terminal(self.dpi)).ok(),
        }
    }

    /// Client pixel of the top-left corner of the focused pane's first cell: the pane's origin
    /// plus the padding (the pane area's without a terminal tab).
    fn terminal_origin(&self) -> (f32, f32) {
        let pad = padding_px(self.dpi);
        let (x, y) = self
            .tabs
            .focused_pane()
            .map_or_else(|| self.chrome.terminal_corner(), |p| rect_origin(p.rect));
        (x + pad, y + pad)
    }

    /// Lays the chrome out for `client_px` and the current tabs, gives the window its regions,
    /// lays every terminal tab's panes out in the pane area and recomputes the grid of every
    /// pane that is seen in its tab for its rectangle (at least 1 x 1), resizing each session whose
    /// grid changed.
    fn relayout(&mut self, window: &Window, client_px: (u32, u32)) {
        self.client = client_px;
        if client_px.0 == 0 || client_px.1 == 0 {
            return;
        }
        let composing = self.tabs.composing_origin();
        let in_view = !self.terminal_active();
        let mut regions = self.chrome.relayout(client_px, self.dpi, self.tabs.len());
        let (area, dpi) = (self.chrome.terminal_rect(), self.dpi);
        if let Some(term) = self.tabs.active_mut().and_then(Tab::terminal_mut) {
            term.place(area, dpi);
        }
        if in_view {
            // A view's pane holds buttons, not text: the arrow cursor there.
            regions.text_area = None;
        }
        self.field_regions(&mut regions);
        self.check_tab_drag();
        self.check_pane_drag();
        self.header_regions(&mut regions);
        // The separators of the active tab show a resize cursor, and the whole client area
        // while one is dragged; the window never clears that cursor itself.
        self.check_separator_drag();
        (regions.resize, regions.drag_cursor) = self.separator_regions();
        if self.moving_pane().is_some() {
            regions.resize.clear();
        }
        window.set_chrome_regions(regions);
        // The pane changed size: Agent usage's scroll stays within its content.
        let pane = self.chrome.layout().pane;
        if let Some(usage) = self.tabs.active_mut().and_then(Tab::usage_mut) {
            let _ = usage.layout(pane);
        }
        self.header_relaid();
        // The composing pane moved: its IME windows follow on the next frame.
        if tabs::ime_moved(composing, self.tabs.composing_origin()) {
            self.ime_area_due = true;
        }
        let Some(cell) = self.metrics() else {
            return;
        };
        let shared = &self.shared;
        let now = Instant::now();
        for (id, tab) in self.tabs.terminals_mut() {
            tab.place(area, dpi);
            // A pane behind the maximized one keeps its size until it is seen (E17).
            let (focused, maximized) = (tab.focused, tab.is_maximized());
            let seen = |pane: &&mut Pane| !maximized || pane.id == focused;
            for term in tab.panes.iter_mut().filter(seen) {
                let Some(grid) = term.screen.on_layout(tabs::rect_size(term.rect), cell, dpi)
                else {
                    continue;
                };
                // The application redraws for its new size: not the agent working.
                term.agent.on_user_input(now, InputKind::Resize);
                if let Some(bar) = self.search.as_mut().filter(|bar| bar.pane == term.id) {
                    bar.on_change();
                }
                debug!(
                    tab = id.0,
                    pane = term.id.0,
                    cols = grid.cols,
                    rows = grid.rows,
                    "grid changed"
                );
                if let Some(Err(err)) = with_session(shared, term.session, |s| s.resize(grid)) {
                    debug!(error = %err, "session resize not applied");
                }
            }
        }
    }

    /// The session of the active tab's focused pane, once started (never for a view).
    fn session(&self) -> Option<SessionId> {
        self.tabs.focused_pane().and_then(|p| p.session)
    }

    /// Whether the active tab is a terminal (not a view).
    fn terminal_active(&self) -> bool {
        self.tabs.active().is_some_and(Tab::is_terminal)
    }

    /// Runs `f` on the terminal of the focused pane's session, if there is one.
    fn with_terminal<R>(&self, f: impl FnOnce(&mut dolf_term::Terminal) -> R) -> Option<R> {
        with_session(&self.shared, self.session(), |s| s.with_terminal(f))
    }

    /// Shows the active tab's title in the window's title bar (never logged, S17).
    fn show_title(&self, window: &Window) {
        let title = self.tabs.active().map_or("", views::window_label);
        window.set_title(&window_title(title));
    }

    /// Renders the terminal into the pane's frame again (after a selection or scroll change)
    /// and asks for a frame.
    fn refresh(&mut self) -> Control {
        self.render();
        self.redraw()
    }

    /// `Redraw` if the chrome `changed`, else whatever frame is owed.
    fn chrome_changed(&mut self, changed: bool) -> Control {
        if changed {
            self.redraw()
        } else {
            self.pending_frame()
        }
    }

    /// The user acted on the focused pane's session (`kind`): the agent's echo window opens,
    /// and a key or a paste clears its Done.
    fn note_input(&mut self, kind: InputKind) {
        let Some(term) = self.tabs.focused_pane_mut() else {
            return;
        };
        let before = seen(&term.agent);
        term.agent.on_user_input(Instant::now(), kind);
        if seen(&term.agent) != before {
            self.needs_frame = true;
        }
    }
}
