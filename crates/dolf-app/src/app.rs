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
//!   the next agent deadline (the calm, the check after it, the spinner's next frame). Without an
//!   agent neither has anything to do and both block.
//!
//! The session manager lives in [`Shared`], outside the UI thread's stack, so that `main` can
//! close every session even after a panic in the UI thread (security rule S7).

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use dolf_config::state::State;
use dolf_config::{ClipboardSetting, Config};
use dolf_render::{
    CellMetrics, FontSpec, Gpu, GpuPreference, GridRenderer, LogoId, PaneDraw, RectF, RenderError,
    Surface, TextSystem, UiRenderer,
};
use dolf_session::{ExitStatus, Session, SessionError, SessionEvent, SessionId, SessionManager};
use dolf_term::{ClipboardPolicy, GridSize, TerminalConfig};
use dolf_ui::chrome::theme::BG;
use dolf_ui::chrome::theme::PANE_SEPARATOR;
use dolf_ui::views::usage::{UsageLayout, draw_usage};
use dolf_ui::{
    AGENTS, Command, FocusDir, NewSessionLayout, PaneId, SplitDir, draw_new_session, draw_sidebar,
    draw_title_bar, grid_for, overlay_composition, padding_px,
};
use dolf_window::{App, Control, Waker, Window, WindowError, WindowEvent, WindowOptions};
use tracing::{debug, info, warn};

use crate::Options;
use crate::host::{Host, RealHost, osc52_accepted};
use crate::metrics::Recorder;
use crate::shell::ShellError;

// Children of this module, so that they reach the private state of [`Terminal`] (and, for
// `procs`, the private `tabs` types).
#[path = "agents.rs"]
mod agents;
#[path = "chrome.rs"]
mod chrome;
#[path = "deadline.rs"]
mod deadline;
#[path = "input.rs"]
mod input;
#[path = "procs.rs"]
mod procs;
#[path = "tabs.rs"]
mod tabs;
#[path = "usage.rs"]
mod usage;
#[path = "views.rs"]
mod views;

use agents::{Activity, AgentTrack, InputKind};
use chrome::Chrome;
use deadline::Deadlines;
use procs::ProcWorker;
use tabs::{Launched, Pane, Tab, TabId, Tabs};
use views::BranchRead;

/// Window title while the active tab has none; also the suffix of a tab's title.
const TITLE: &str = "DolfTerm";
/// Initial client area (spec: 1280x800 DIP).
const CLIENT_DIP: (u32, u32) = (1280, 800);
/// Grid used when the font metrics are not available yet.
const FALLBACK_GRID: (u16, u16) = (80, 24);
/// Graphics recoveries without a successful present before the app gives up.
const MAX_GPU_RECOVERIES: u32 = 3;

/// Why the session could not be started.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StartError {
    #[error(transparent)]
    Shell(#[from] ShellError),
    #[error(transparent)]
    Session(#[from] SessionError),
}

/// A failure that ends the app with a message to the user. Every message is content-free (codes
/// and fixed text), so it may also be logged.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Fatal {
    #[error("The window could not be created or run ({0}).")]
    Window(#[from] WindowError),
    #[error("The graphics device could not be initialised ({0}).")]
    Graphics(RenderError),
    #[error("The shell could not be started ({0}).")]
    Start(StartError),
    #[error("A background thread could not be started (Win32 error {0}).")]
    Thread(i32),
}

fn thread_error(err: &std::io::Error) -> Fatal {
    Fatal::Thread(err.raw_os_error().unwrap_or(0))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// State shared by the UI thread, the background threads and `main`.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    /// The sessions of every tab (one manager, created before the first tab starts); the
    /// window's closer thread takes it to close them all.
    sessions: Mutex<Option<SessionManager>>,
    /// What each starter thread delivered for its pane, in arrival order.
    started: Mutex<VecDeque<(PaneId, Result<Launched, StartError>)>>,
    /// Session events waiting for the UI thread.
    events: Mutex<VecDeque<SessionEvent>>,
    /// The agents found on `PATH`, once the `dolf-agents` thread looked.
    agents: Mutex<Option<Vec<LogoId>>>,
    /// Branches read by the `dolf-git` threads for New session tabs, in arrival order.
    branches: Mutex<VecDeque<BranchRead>>,
    /// What the `dolf-procs` worker found: the agent under each pane's shell, in arrival
    /// order.
    procs: Mutex<procs::Found>,
    /// What the last `dolf-usage` thread read for Agent usage.
    usage: Mutex<Option<usage::Reading>>,
    /// The window closed: a `dolf-usage` thread still reading gives up.
    usage_stop: AtomicBool,
    /// Starter and closer threads, joined by [`Shared::shutdown`] (all are bounded).
    threads: Mutex<Vec<JoinHandle<()>>>,
    /// The closer thread finished closing every session.
    closed: AtomicBool,
    /// `--test-panic-after-ms` elapsed: the UI thread panics on its next wake.
    #[cfg(debug_assertions)]
    panic_now: AtomicBool,
}

impl Shared {
    /// Joins the background threads and closes every session still open (within the bound of
    /// `SessionManager::close_all`). Runs after the UI thread returned or panicked.
    pub(crate) fn shutdown(&self) {
        self.usage_stop.store(true, Ordering::Relaxed);
        let threads = std::mem::take(&mut *lock(&self.threads));
        for handle in threads {
            let _ = handle.join();
        }
        let manager = lock(&self.sessions).take();
        if let Some(mut manager) = manager {
            manager.close_all();
        }
    }

    /// Keeps `handle` for [`Shared::shutdown`], forgetting the threads that already ended (one
    /// starter and one closer per tab would otherwise pile up).
    fn keep(&self, handle: JoinHandle<()>) {
        let mut threads = lock(&self.threads);
        threads.retain(|t| !t.is_finished());
        threads.push(handle);
    }
}

/// Runs `f` on the session `id`, if the manager still holds it.
fn with_session<R>(
    shared: &Shared,
    id: Option<SessionId>,
    f: impl FnOnce(&Session) -> R,
) -> Option<R> {
    let id = id?;
    let sessions = lock(&shared.sessions);
    sessions.as_ref()?.get(id).map(f)
}

/// The GPU objects of the window; recreated together after a device loss.
#[derive(Debug)]
struct Gfx {
    gpu: Gpu,
    surface: Surface,
    renderer: GridRenderer,
    /// The chrome, drawn with Direct2D over the grid.
    ui: UiRenderer,
}

impl Gfx {
    fn new(hwnd: isize, size: (u32, u32), text: &TextSystem, dpi: u32) -> Result<Gfx, RenderError> {
        let gpu = Gpu::new(GpuPreference::Hardware)?;
        let surface = Surface::for_window(&gpu, hwnd, size.0, size.1)?;
        let renderer = GridRenderer::new(&gpu, text, FontSpec::terminal(dpi))?;
        let mut ui = UiRenderer::new(&gpu, text)?;
        ui.set_dpi(dpi);
        Ok(Gfx {
            gpu,
            surface,
            renderer,
            ui,
        })
    }

    /// Whether `err` (from a call on these objects) means the device must be recreated.
    fn is_lost(&self, err: &RenderError) -> bool {
        matches!(err, RenderError::DeviceLost) || self.gpu.check_device().is_err()
    }
}

/// Starts the window and runs it until it closes. Returns the failure to report, if any.
pub(crate) fn run(config: &Config, options: &Options, shared: &Arc<Shared>) -> Result<(), Fatal> {
    let window = Window::create(&WindowOptions {
        title: TITLE.to_owned(),
        client_dip: CLIENT_DIP,
        visible: true,
        custom_frame: true,
        icon_resource: Some(1),
        test_commands: test_commands(options),
    })?;
    let waker = window.waker();
    let dpi = window.dpi();
    let client = window.client_size_px();
    let text = TextSystem::new().map_err(Fatal::Graphics)?;
    let mut chrome = Chrome::new();
    chrome.maximized = window.is_maximized();
    window.set_chrome_regions(chrome.relayout(client, dpi, 1));
    // DirectWrite metrics are cheap; the GPU device is the slow part and is created while the
    // shell starts.
    let grid = text
        .cell_metrics(&FontSpec::terminal(dpi))
        .ok()
        .and_then(|cell| grid_for(chrome.pane_size(), cell, padding_px(dpi)))
        .unwrap_or_else(|| GridSize::new(FALLBACK_GRID.0, FALLBACK_GRID.1));

    let (tx, rx) = mpsc::channel();
    spawn_forwarder(shared, rx, &waker)?;
    *lock(&shared.sessions) = Some(SessionManager::new(tx));
    let terminal = terminal_config(config);
    let mut tabs = Tabs::default();
    if let Some(first) = tabs
        .new_tab(grid)
        .and_then(|id| tabs.get(id))
        .and_then(Tab::focused_pane_id)
    {
        tabs::spawn_starter(shared, &waker, config, terminal.clone(), first, grid, None)?;
    }
    spawn_agent_scan(shared, &waker);
    let (procs, deadlines) = spawn_agent_status(shared, &waker)?;
    #[cfg(debug_assertions)]
    if let Some(after) = options.test_panic_after {
        arm_test_panic(shared, &waker, after)?;
    }

    let state_path = state_path(options);
    let state = state_path
        .as_deref()
        .map_or_else(State::default, load_state);

    let gfx = Gfx::new(window.hwnd(), client, &text, dpi).map_err(Fatal::Graphics)?;
    info!(
        cols = grid.cols,
        rows = grid.rows,
        dpi,
        warp = gfx.gpu.is_warp(),
        "window ready"
    );
    let mut app = Terminal {
        shared: Arc::clone(shared),
        waker: waker.clone(),
        text,
        gfx: Some(gfx),
        tabs,
        chrome,
        ime_anchor: None,
        ime_area_due: false,
        host: host(options),
        config: config.clone(),
        session_config: terminal,
        test_commands: test_commands(options),
        spawn_grid: grid,
        client,
        inbox: VecDeque::new(),
        dpi,
        focused: false,
        minimized: false,
        closing: false,
        needs_frame: true,
        recoveries: 0,
        frame_token: false,
        fatal: None,
        metrics: options.metrics_dir.clone().map(Recorder::new),
        last_shell_tab: None,
        state,
        state_path,
        state_tx: None,
        view_keys: views::ViewHeld::default(),
        separator_drag: None,
        procs,
        deadlines,
        deadline_set: None,
        spinner_at: Instant::now(),
        spinner_frames: 0,
        usage: usage::Reader::new(usage::logs(config, options)),
        #[cfg(debug_assertions)]
        usage_fixture: options.dev_usage_fixture,
        #[cfg(debug_assertions)]
        rows_dir: options.test_host_dir.clone(),
    };
    app.relayout(&window, client);
    // The first frame (the empty grid) is drawn without waiting for the session.
    waker.wake();
    dolf_window::run(&window, &mut app)?;
    app.fatal.map_or(Ok(()), Err)
}

/// What every session's terminal is made with, from the configuration.
fn terminal_config(config: &Config) -> TerminalConfig {
    TerminalConfig {
        scrollback_lines: config.scrollback_lines,
        clipboard: match config.clipboard {
            ClipboardSetting::Disabled => ClipboardPolicy::Disabled,
            ClipboardSetting::CopyOnly => ClipboardPolicy::CopyOnly,
        },
    }
}

/// The clipboard and dialogs: the real ones, or the test host's files with `--test-host-dir`
/// (debug builds only, security rule S10).
fn host(options: &Options) -> Box<dyn Host> {
    #[cfg(debug_assertions)]
    if let Some(dir) = &options.test_host_dir {
        return Box::new(crate::host::TestHost::new(dir.clone()));
    }
    let _ = options;
    Box::new(RealHost)
}

/// Where `state.toml` lives: `%LOCALAPPDATA%\DolfTerm\state.toml`, or (debug builds with
/// `--test-host-dir` only) the test host's directory, so tests never touch the user's. A
/// measurement run (`--metrics-dir`, which `dolf-uibench` drives on the release build) has none:
/// it neither reads nor writes `state.toml`, so the bench never touches the user's and its runs
/// do not depend on what an earlier session remembered. Any other debug run given
/// `--test-state-dir` (every end-to-end test launch) keeps it in that directory.
fn state_path(options: &Options) -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(dir) = &options.test_host_dir {
        return Some(dir.join("state.toml"));
    }
    if options.metrics_dir.is_some() {
        return None;
    }
    #[cfg(debug_assertions)]
    if let Some(dir) = &options.test_state_dir {
        return Some(dir.join("state.toml"));
    }
    dolf_platform::paths::data_dir().map(|dir| dir.join("state.toml"))
}

/// Loads `state.toml` (S21: bounded, validated); an invalid one is ignored and rewritten on the
/// next save. Nothing of its content is logged.
fn load_state(path: &std::path::Path) -> State {
    let names: Vec<&str> = AGENTS.iter().map(|(name, _)| *name).collect();
    let (state, rewrite) = State::load(path, &names);
    if rewrite {
        info!("state.toml ignored; it is rewritten on the next save");
    }
    state
}

/// Whether the window acts on `"DolfTerm.TestCommand"`: debug builds launched with
/// `--test-host-dir` only (like S10). Release builds never even register the message.
fn test_commands(options: &Options) -> bool {
    #[cfg(debug_assertions)]
    return options.test_host_dir.is_some();
    #[cfg(not(debug_assertions))]
    {
        let _ = options;
        false
    }
}

/// The window title for a tab titled `title`.
fn window_title(title: &str) -> String {
    if title.is_empty() {
        TITLE.to_owned()
    } else {
        format!("{title} — {TITLE}")
    }
}

/// Moves session events into [`Shared::events`] and wakes the UI. Ends when every sender is gone
/// (all sessions closed); never joined, it holds nothing that needs cleaning up.
fn spawn_forwarder(
    shared: &Arc<Shared>,
    rx: Receiver<SessionEvent>,
    waker: &Waker,
) -> Result<(), Fatal> {
    let shared = Arc::clone(shared);
    let waker = waker.clone();
    thread::Builder::new()
        .name("dolf-events".into())
        .spawn(move || {
            for event in rx {
                lock(&shared.events).push_back(event);
                waker.wake();
            }
        })
        .map_err(|e| thread_error(&e))?;
    Ok(())
}

/// Looks for the agent CLIs on `PATH` on a `dolf-agents` thread (only whether the files exist,
/// S18: nothing is run), hands the list to the UI through [`Shared::agents`] and ends. Only the
/// number found is logged, never names or paths.
///
/// The thread is detached, not kept for [`Shared::shutdown`]: a check on an unreachable network
/// directory of `PATH` can take any time, and the thread holds nothing that needs cleaning up
/// (the `Shared` it writes to outlives it through its own `Arc`). Without it the sidebar just
/// shows no agents.
fn spawn_agent_scan(shared: &Arc<Shared>, waker: &Waker) {
    let scanned = Arc::clone(shared);
    let waker = waker.clone();
    let scan = thread::Builder::new()
        .name("dolf-agents".into())
        .spawn(move || {
            let system = dolf_platform::RealSystem;
            let found: Vec<LogoId> = AGENTS
                .iter()
                .filter(|(name, _)| dolf_platform::is_on_path(OsStr::new(name), &system))
                .map(|&(_, logo)| logo)
                .collect();
            info!(found = found.len(), "agents detected");
            *lock(&scanned.agents) = Some(found);
            waker.wake();
        });
    if let Err(err) = scan {
        warn!(code = err.raw_os_error(), "agent scan not started");
        // Delivered as none found, so neither the UI nor `--metrics-dir`'s `ready` waits.
        *lock(&shared.agents) = Some(Vec::new());
    }
}

/// Starts the two threads of the agent status: the `dolf-procs` worker, whose findings go to
/// [`Shared::procs`], and the `dolf-deadline` thread. Both wake the UI and block when idle.
fn spawn_agent_status(
    shared: &Arc<Shared>,
    waker: &Waker,
) -> Result<(ProcWorker, Deadlines), Fatal> {
    let procs = {
        let shared = Arc::clone(shared);
        let waker = waker.clone();
        ProcWorker::spawn(move |found| {
            lock(&shared.procs).extend(found);
            waker.wake();
        })
        .map_err(|e| thread_error(&e))?
    };
    let waker = waker.clone();
    let deadlines = Deadlines::spawn(move || waker.wake()).map_err(|e| thread_error(&e))?;
    Ok((procs, deadlines))
}

/// `--test-panic-after-ms` (debug builds only): after `after`, the UI thread panics on its next
/// wake, so the test can check that `main` still closes the sessions.
#[cfg(debug_assertions)]
fn arm_test_panic(
    shared: &Arc<Shared>,
    waker: &Waker,
    after: std::time::Duration,
) -> Result<(), Fatal> {
    let shared = Arc::clone(shared);
    let waker = waker.clone();
    thread::Builder::new()
        .name("dolf-test-panic".into())
        .spawn(move || {
            thread::sleep(after);
            shared.panic_now.store(true, Ordering::SeqCst);
            waker.wake();
        })
        .map_err(|e| thread_error(&e))?;
    Ok(())
}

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
    /// Something changed since the last presented frame.
    needs_frame: bool,
    /// Graphics recoveries since the last successful present.
    recoveries: u32,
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
    /// The keys that went down in a view and are not released yet: their repeats and releases
    /// never reach a terminal.
    view_keys: views::ViewHeld,
    /// The separator being dragged, if any (E12).
    separator_drag: Option<input::SeparatorDrag>,
    /// The `dolf-procs` worker: which agent runs under each session's shell.
    procs: ProcWorker,
    /// The `dolf-deadline` thread: wakes the UI at `deadline_set`.
    deadlines: Deadlines,
    /// The deadline last given to `deadlines` (None: it waits for nothing).
    deadline_set: Option<Instant>,
    /// When the spinner of the Working rows last moved, and how many frames it has moved.
    spinner_at: Instant,
    spinner_frames: u64,
    /// The readings of the agents' logs, for Agent usage.
    usage: usage::Reader,
    /// Debug builds only (`--dev-usage-fixture`, S24): Agent usage shows the sample data.
    #[cfg(debug_assertions)]
    usage_fixture: bool,
    /// Debug builds only (`--test-host-dir`): where test command 5 writes the sidebar rows.
    #[cfg(debug_assertions)]
    rows_dir: Option<PathBuf>,
}

/// What a pane's row shows of its agent: the logo and the status.
fn seen(track: &AgentTrack) -> (Option<usize>, Activity) {
    (track.agent(), track.activity())
}

/// The agent bookkeeping of one session event of `pane`: output and title changes are
/// activity and ask the `dolf-procs` worker which agent runs in the session; `OSC 9;4`
/// progress goes to the agent's status (taking it also lets the next progress send a new
/// event). True if what the pane's row shows changed.
fn track_event(shared: &Shared, procs: &ProcWorker, term: &mut Pane, event: &SessionEvent) -> bool {
    let before = seen(&term.agent);
    let now = Instant::now();
    match event {
        SessionEvent::Output(id)
        | SessionEvent::TitleChanged(id, _)
        | SessionEvent::TitleReset(id) => {
            term.agent.on_output(now);
            if let Some(pid) = with_session(shared, Some(*id), Session::pid) {
                procs.request(term.id, pid);
            }
        }
        SessionEvent::Progress(id, _) => {
            if let Some(p) = with_session(shared, Some(*id), Session::take_progress).flatten() {
                term.agent.on_progress(p, now);
            }
        }
        SessionEvent::Bell(_) | SessionEvent::ClipboardStore(_) | SessionEvent::Exited(..) => {}
    }
    seen(&term.agent) != before
}

/// Draws one frame with `draw` and presents it with `present`, keeping `token` (the frame
/// already holds the swap chain's frame-latency token, see `Terminal::frame`) up to date.
///
/// Only a successful `Present` is known to give the token back. After a failed one the token
/// stays held, so the next frame is drawn without waiting on a waitable that may never signal
/// (a device loss replaces the swap chain, and `Terminal::recover` resets the token).
fn draw_and_present<G, E>(
    token: &mut bool,
    gfx: &mut G,
    draw: impl FnOnce(&mut G) -> Result<(), E>,
    present: impl FnOnce(&mut G) -> Result<(), E>,
) -> Result<(), E> {
    draw(gfx)?;
    let presented = present(gfx);
    if presented.is_ok() {
        *token = false;
    }
    presented
}

/// The result of a frame's UI layer (the chrome over the grid) as the frame's result: a lost
/// device fails the frame, so the app recreates the graphics; any other failure loses only the
/// chrome of this frame, logged by its code, and the grid underneath is still presented.
///
/// Without a grid (`grid_drawn` is false: a view is active, and the UI layer draws the whole
/// target) a failure fails the frame too: nothing of it was drawn, so it is not presented. The
/// window keeps the last frame, `needs_frame` stays set and the next frame draws it again.
fn ui_layer_result(
    result: Result<(), RenderError>,
    grid_drawn: bool,
    lost: impl FnOnce(&RenderError) -> bool,
) -> Result<(), RenderError> {
    match result {
        Err(err) if grid_drawn && !lost(&err) => {
            let hresult = match err {
                RenderError::Hresult(code) => Some(code),
                _ => None,
            };
            warn!(
                ?hresult,
                "UI layer not drawn; presenting the grid without it"
            );
            Ok(())
        }
        result => result,
    }
}

/// `Exit` wins over `Redraw`, which wins over `Idle`.
fn merge(a: Control, b: Control) -> Control {
    match (a, b) {
        (Control::Exit, _) | (_, Control::Exit) => Control::Exit,
        (Control::Redraw, _) | (_, Control::Redraw) => Control::Redraw,
        (Control::Idle, Control::Idle) => Control::Idle,
    }
}

/// The top-left corner of `r`, in client pixels.
fn rect_origin(r: dolf_window::RectPx) -> (f32, f32) {
    #[allow(clippy::cast_precision_loss)]
    let origin = (r.x as f32, r.y as f32);
    origin
}

/// What the grid renderer draws of the terminal tab `term`: every pane, its first cell at its
/// rectangle's corner plus the padding `pad`, and nothing outside its rectangle. The focused pane
/// draws the block cursor while the window has the focus (`focused`), the others a hollow one.
fn pane_draws(term: &tabs::TerminalTab, focused: bool, pad: f32) -> Vec<PaneDraw<'_>> {
    term.panes
        .iter()
        .map(|p| {
            let (x, y) = rect_origin(p.rect);
            PaneDraw {
                frame: p.screen.frame(),
                origin_px: (x + pad, y + pad),
                clip_px: clip_rect(p.rect),
                focused: focused && p.id == term.focused,
            }
        })
        .collect()
}

/// The lines between the panes of `term`, in DIPs, laid out in the chrome's pane area.
fn separator_rects(term: &tabs::TerminalTab, chrome: &Chrome) -> Vec<RectF> {
    term.tree
        .layout(chrome.pane_rect(), tabs::SEPARATOR_PX)
        .separators
        .iter()
        .map(|s| chrome.rect_to_dip(s.rect))
        .collect()
}

/// `r` as the renderer's clip rectangle.
fn clip_rect(r: dolf_window::RectPx) -> dolf_render::RectPx {
    dolf_render::RectPx {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
    }
}

fn exit_kind(status: &ExitStatus) -> &'static str {
    match status {
        ExitStatus::Exited(_) => "exited",
        ExitStatus::Killed => "killed",
        ExitStatus::Failed(_) => "failed",
    }
}

impl Terminal {
    fn redraw(&mut self) -> Control {
        self.needs_frame = true;
        Control::Redraw
    }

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
            .map_or_else(|| self.chrome.pane_origin(), |p| rect_origin(p.rect));
        (x + pad, y + pad)
    }

    /// Lays the chrome out for `client_px` and the current tabs, gives the window its regions,
    /// lays every terminal tab's panes out in the pane area and recomputes the grid of every
    /// pane for its rectangle (at least 1 x 1), resizing each session whose grid changed.
    fn relayout(&mut self, window: &Window, client_px: (u32, u32)) {
        self.client = client_px;
        if client_px.0 == 0 || client_px.1 == 0 {
            return;
        }
        let composing = self.tabs.composing_origin();
        let mut regions = self.chrome.relayout(client_px, self.dpi, self.tabs.len());
        if !self.terminal_active() {
            // A view's pane holds buttons, not text: the arrow cursor there.
            regions.text_area = None;
        }
        // The separators of the active tab show a resize cursor, and the whole client area
        // while one is dragged; the window never clears that cursor itself.
        self.check_separator_drag();
        (regions.resize, regions.drag_cursor) = self.separator_regions();
        window.set_chrome_regions(regions);
        // The pane changed size: Agent usage's scroll stays within its content.
        let pane = self.chrome.layout().pane;
        if let Some(usage) = self.tabs.active_mut().and_then(Tab::usage_mut) {
            let _ = usage.layout(pane);
        }
        let area = self.chrome.pane_rect();
        if let Some(term) = self.tabs.active_mut().and_then(Tab::terminal_mut) {
            term.place(area);
        }
        // The composing pane moved: its IME windows follow on the next frame.
        if tabs::ime_moved(composing, self.tabs.composing_origin()) {
            self.ime_area_due = true;
        }
        let Some(cell) = self.metrics() else {
            return;
        };
        let (dpi, shared) = (self.dpi, &self.shared);
        let now = Instant::now();
        for (id, tab) in self.tabs.terminals_mut() {
            tab.place(area);
            for term in &mut tab.panes {
                let Some(grid) = term.screen.on_layout(tabs::rect_size(term.rect), cell, dpi)
                else {
                    continue;
                };
                // The application redraws for its new size: not the agent working.
                term.agent.on_user_input(now, InputKind::Resize);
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

    /// Renders the active tab's focused pane into its frame, with the IME composition (if any)
    /// drawn at the cursor on top.
    fn render(&mut self) {
        if let Some(pane) = self.tabs.active().and_then(Tab::focused_pane_id) {
            self.render_pane(pane);
        }
    }

    /// Renders every pane of the active tab (all of them are visible), which then has no pane
    /// left with output it has not shown.
    fn render_visible(&mut self) {
        let panes = self
            .tabs
            .active()
            .and_then(Tab::terminal)
            .map_or_else(Vec::new, |t| t.tree.leaves());
        for pane in panes {
            self.render_pane(pane);
        }
    }

    /// Renders the pane `pane` of the active tab into its frame; the focused pane gets its IME
    /// composition (if any) drawn at the cursor on top.
    fn render_pane(&mut self, pane: PaneId) {
        let Some(term) = self.tabs.active_mut().and_then(Tab::terminal_mut) else {
            return;
        };
        let focused = term.focused == pane;
        let Some(tab) = term.pane_mut(pane) else {
            return;
        };
        tab.dirty = false;
        let frame = tab.screen.frame_mut();
        let live_cursor = with_session(&self.shared, tab.session, |s| {
            s.with_terminal(|t| {
                t.render_into(frame);
                let at = t.cursor();
                (at.row, at.col)
            })
        });
        if !focused {
            return;
        }
        let (Some(composition), Some(live_cursor)) = (&tab.composition, live_cursor) else {
            return;
        };
        // The shown cursor, or where the hidden one is.
        let at = frame.cursor.map_or(live_cursor, |c| (c.row, c.col));
        overlay_composition(frame, composition, at);
        if self.ime_anchor != Some(at) {
            self.ime_anchor = Some(at);
            self.ime_area_due = true;
        }
    }

    /// Moves the IME windows to the composition's cell, in client pixels.
    fn place_ime(&self, window: &Window) {
        let (Some((row, col)), Some(cell)) = (self.ime_anchor, self.metrics()) else {
            return;
        };
        let origin = self.terminal_origin();
        let x = origin.0 + cell.width_px * f32::from(col);
        let y = origin.1 + cell.height_px * f32::from(row);
        // Client coordinates are far inside the `i32` range.
        #[allow(clippy::cast_possible_truncation)]
        let (x, y, h) = (
            x.round() as i32,
            y.round() as i32,
            cell.height_px.round() as i32,
        );
        window.set_ime_area(x, y, h);
    }

    /// `Redraw` if the chrome `changed`, else whatever frame is owed.
    fn chrome_changed(&mut self, changed: bool) -> Control {
        if changed {
            self.redraw()
        } else {
            self.pending_frame()
        }
    }

    /// `Redraw` while a frame is owed (some handler changed what is shown), else `Idle`.
    fn pending_frame(&self) -> Control {
        if self.needs_frame {
            Control::Redraw
        } else {
            Control::Idle
        }
    }

    /// Handles a [`render`](RenderError) failure of the current graphics objects.
    fn on_render_error(&mut self, err: &RenderError) {
        let lost = self.gfx.as_ref().is_some_and(|gfx| gfx.is_lost(err));
        if lost {
            warn!("graphics device lost; recreating");
            self.gfx = None;
        } else {
            warn!(error = %err, "render call failed");
        }
    }

    /// Recreates the graphics objects after a loss. Sessions are untouched.
    fn recover(&mut self, window: &Window) -> Control {
        let size = window.client_size_px();
        if self.minimized || size.0 == 0 || size.1 == 0 {
            // Retried on the next resize (the swap chain cannot have a zero size).
            return Control::Idle;
        }
        self.recoveries += 1;
        match Gfx::new(window.hwnd(), size, &self.text, self.dpi) {
            Ok(gfx) => {
                info!(
                    attempt = self.recoveries,
                    warp = gfx.gpu.is_warp(),
                    "graphics recreated"
                );
                self.gfx = Some(gfx);
                // A new swap chain starts with its frame token available.
                self.frame_token = false;
                self.relayout(window, size);
                self.redraw()
            }
            Err(err) if self.recoveries >= MAX_GPU_RECOVERIES => {
                warn!(error = %err, "graphics recreation failed; giving up");
                self.fatal = Some(Fatal::Graphics(err));
                Control::Exit
            }
            Err(err) => {
                warn!(error = %err, attempt = self.recoveries, "graphics recreation failed");
                self.redraw()
            }
        }
    }

    fn on_resize(&mut self, window: &Window, client_px: (u32, u32)) -> Control {
        self.minimized = false;
        let result = match &mut self.gfx {
            Some(gfx) => gfx.surface.resize(&gfx.gpu, client_px.0, client_px.1),
            None => Ok(()),
        };
        if let Err(err) = result {
            self.on_render_error(&err);
        }
        self.relayout(window, client_px);
        self.redraw()
    }

    fn on_dpi(&mut self, window: &Window, dpi: u32) -> Control {
        self.dpi = dpi;
        self.ime_area_due = self
            .tabs
            .focused_pane()
            .is_some_and(|t| t.composition.is_some());
        let result = match &mut self.gfx {
            Some(gfx) => gfx
                .renderer
                .set_font(&gfx.gpu, &self.text, FontSpec::terminal(dpi)),
            None => Ok(()),
        };
        if let Err(err) = result {
            self.on_render_error(&err);
        }
        self.relayout(window, window.client_size_px());
        self.redraw()
    }

    fn on_close(&mut self) -> Control {
        if self.closing {
            return Control::Idle;
        }
        self.closing = true;
        if let Some(metrics) = self.metrics.as_mut()
            && let Err(err) = metrics.finish()
        {
            warn!(kind = ?err.kind(), "metrics not written");
        }
        if self.tabs.panes().all(|pane| pane.session.is_none()) {
            // Nothing started yet: `main` waits for the starters and closes what they started.
            return Control::Exit;
        }
        info!(
            tabs = self.tabs.len(),
            "close requested; closing the sessions"
        );
        for pane in self.tabs.panes() {
            let _ = with_session(&self.shared, pane.session, Session::begin_close);
        }
        let shared = Arc::clone(&self.shared);
        let waker = self.waker.clone();
        let closer = thread::Builder::new()
            .name("dolf-close".into())
            .spawn(move || {
                let manager = lock(&shared.sessions).take();
                if let Some(mut manager) = manager {
                    manager.close_all();
                }
                shared.closed.store(true, Ordering::SeqCst);
                waker.wake();
            });
        match closer {
            Ok(handle) => {
                self.shared.keep(handle);
                Control::Idle
            }
            // `main` closes the sessions itself.
            Err(_) => Control::Exit,
        }
    }

    fn on_wake(&mut self, window: &Window) -> Control {
        #[cfg(debug_assertions)]
        assert!(
            !self.shared.panic_now.load(Ordering::SeqCst),
            "test panic requested with --test-panic-after-ms"
        );
        let started = std::mem::take(&mut *lock(&self.shared.started));
        let mut control = Control::Idle;
        for (pane, result) in started {
            control = merge(control, self.on_started(window, pane, result));
            if control == Control::Exit {
                return control;
            }
        }
        let agents = lock(&self.shared.agents).take();
        if let Some(agents) = agents {
            // The sidebar's footer and New session's agent picker show them.
            let shown =
                self.chrome.sidebar_open || self.tabs.active().and_then(Tab::new_session).is_some();
            let redraw = agents != self.chrome.agents && shown;
            self.chrome.agents = agents;
            if redraw {
                control = merge(control, self.redraw());
            }
            if let Some(metrics) = self.metrics.as_mut()
                && let Err(err) = metrics.on_agents(redraw)
            {
                warn!(kind = ?err.kind(), "metrics ready file not written");
            }
        }
        control = merge(control, self.on_branches());
        control = merge(control, self.on_usage());
        let working = self.working();
        let mut agents_changed = self.on_agent_results(Instant::now());
        std::mem::swap(&mut self.inbox, &mut *lock(&self.shared.events));
        while let Some(event) = self.inbox.pop_front() {
            control = merge(control, self.on_session_event(window, event));
            if control == Control::Exit {
                self.inbox.clear();
                return control;
            }
        }
        if self.shared.closed.load(Ordering::SeqCst) {
            return Control::Exit;
        }
        agents_changed |= self.on_agent_clock(Instant::now());
        if agents_changed {
            control = merge(control, self.redraw());
        }
        if self.working() < working {
            self.refresh_usage();
        }
        if self.needs_frame {
            control = merge(control, Control::Redraw);
        }
        control
    }

    /// Applies what the `dolf-procs` worker found, for the panes that still exist with their
    /// session (a closed pane's result is dropped; a pane id is never reused, and a pane's
    /// session never changes). True if a row changed.
    fn on_agent_results(&mut self, now: Instant) -> bool {
        let found = std::mem::take(&mut *lock(&self.shared.procs));
        let mut changed = false;
        for (id, agent) in found {
            let Some((tab, term)) = self.tabs.panes_mut().find(|(_, p)| p.id == id) else {
                continue;
            };
            if term.session.is_none() {
                continue;
            }
            let before = seen(&term.agent);
            term.agent.on_agent(agent, now);
            if seen(&term.agent) != before {
                debug!(
                    tab = tab.0,
                    pane = id.0,
                    agent = agent.is_some(),
                    "agent changed"
                );
                changed = true;
            }
        }
        changed
    }

    /// Runs the agent deadlines that came due by `now` (a calm ends in Done; the check after it
    /// asks for one more snapshot) and moves the spinner when its frame is due. True if a row
    /// changed.
    fn on_agent_clock(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for (_, term) in self.tabs.panes_mut() {
            if term.agent.deadline().is_none_or(|at| at > now) {
                continue;
            }
            let before = seen(&term.agent);
            if term.agent.on_deadline(now)
                && let Some(pid) = with_session(&self.shared, term.session, Session::pid)
            {
                self.procs.request(term.id, pid);
            }
            changed |= seen(&term.agent) != before;
        }
        if self.spinner_due(now).is_some_and(|at| at <= now) {
            self.spinner_frames = self.spinner_frames.wrapping_add(1);
            self.spinner_at = now;
            changed = true;
        }
        changed
    }

    /// When the spinner's next frame is due: only while a row of the open sidebar is Working
    /// and the window is not minimized.
    fn spinner_due(&self, now: Instant) -> Option<Instant> {
        let working = self.chrome.sidebar_open
            && self
                .tabs
                .panes()
                .any(|t| t.agent.activity() == Activity::Working);
        agents::spinner_due(working, self.minimized, self.spinner_at, now)
    }

    /// The phase of the spinner the Working rows draw.
    fn spinner_phase(&self) -> u8 {
        agents::spinner_phase(self.spinner_frames)
    }

    /// Gives the `dolf-deadline` thread the next agent deadline, if it changed. After a wake
    /// the thread may have fired the one it had, so a pending one is given again.
    fn sync_deadline(&mut self, woke: bool) {
        let now = Instant::now();
        let next =
            agents::next_deadline(self.tabs.panes().map(|t| &t.agent), self.spinner_due(now));
        if next != self.deadline_set || (woke && next.is_some()) {
            self.deadlines.set(next);
            self.deadline_set = next;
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

    /// Test command 5 (debug builds with `--test-host-dir` only): writes the sidebar rows to
    /// `rows.txt` in the test host's folder, one `tab=<i> logo=<agent index|terminal>
    /// status=<idle|working|done> pane=<id> focused=<0|1> cols=<n> rows=<n> rect=<x>,<y>,<w>,<h>
    /// drag=<0|1>` line each (the pane's grid and its rectangle in client pixels, and whether a
    /// separator drag is active in the window; no titles or folders).
    #[cfg(debug_assertions)]
    fn dump_rows(&self) {
        use std::fmt::Write as _;

        use dolf_ui::RowStatus;
        let Some(dir) = &self.rows_dir else {
            return;
        };
        let mut text = String::new();
        for row in chrome::session_rows(&self.tabs, Instant::now(), 0) {
            let logo = AGENTS
                .iter()
                .position(|&(_, logo)| logo == row.logo)
                .map_or_else(|| "terminal".to_owned(), |i| i.to_string());
            let status = match row.status {
                RowStatus::None => "idle",
                RowStatus::Working { .. } => "working",
                RowStatus::Done => "done",
            };
            let pane = self
                .tabs
                .iter()
                .nth(row.tab)
                .and_then(Tab::terminal)
                .and_then(|t| t.pane(row.pane));
            let (grid, r) = pane.map_or((self.spawn_grid, dolf_window::RectPx::default()), |p| {
                (p.screen.grid(), p.rect)
            });
            let _ = writeln!(
                text,
                "tab={} logo={logo} status={status} pane={} focused={} cols={} rows={} rect={},{},{},{} drag={}",
                row.tab,
                row.pane.0,
                u8::from(row.focused),
                grid.cols,
                grid.rows,
                r.x,
                r.y,
                r.w,
                r.h,
                u8::from(self.separator_drag.is_some())
            );
        }
        // Written whole, then renamed, so a reader never sees half of it.
        let tmp = dir.join("rows.txt.tmp");
        let written =
            std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, dir.join("rows.txt")));
        if let Err(err) = written {
            debug!(kind = ?err.kind(), "rows not written");
        }
    }

    /// Routes a session event to its pane by session id. Events of a session whose pane is
    /// gone (closed, or after its `Exited`) are dropped.
    fn on_session_event(&mut self, window: &Window, event: SessionEvent) -> Control {
        let id = match &event {
            SessionEvent::Output(id)
            | SessionEvent::TitleChanged(id, _)
            | SessionEvent::TitleReset(id)
            | SessionEvent::Bell(id)
            | SessionEvent::ClipboardStore(id)
            | SessionEvent::Progress(id, _)
            | SessionEvent::Exited(id, _) => *id,
        };
        // The focused pane of the active tab: it gets the input, the clipboard and the window
        // title. Every pane of the active tab is visible.
        let active = self.session() == Some(id);
        let shared = &self.shared;
        let Some((tab_id, pane_id)) = self.tabs.by_session(id) else {
            return Control::Idle;
        };
        let visible = self.tabs.active().is_some_and(|t| t.id == tab_id);
        let Some(pane) = self.tabs.pane_mut(tab_id, pane_id) else {
            return Control::Idle;
        };
        let agent_changed = track_event(shared, &self.procs, pane, &event);
        let control = match event {
            SessionEvent::Output(_) if visible => {
                self.render_pane(pane_id);
                if active && let Some(metrics) = self.metrics.as_mut() {
                    metrics.on_output(Instant::now());
                }
                self.redraw()
            }
            SessionEvent::Output(_) => {
                // A background tab: acknowledge (or its session sends no more output events)
                // without rendering, and render it when it is activated.
                let _ = with_session(shared, Some(id), |s| s.with_terminal(|_| ()));
                pane.dirty = true;
                Control::Idle
            }
            SessionEvent::TitleChanged(..) | SessionEvent::TitleReset(_) => {
                // The current title (already sanitised by the terminal); reading it also
                // acknowledges the event.
                let title = with_session(shared, Some(id), |s| {
                    s.with_terminal(|t| t.title().map(str::to_owned))
                })
                .flatten();
                pane.title = title.unwrap_or_default();
                pane.changed_at = Instant::now();
                if active {
                    self.show_title(window);
                }
                // The tab and its sidebar row show it.
                self.redraw()
            }
            SessionEvent::Bell(_) => {
                // Acknowledge so later bells are reported; a background tab keeps a mark.
                let _ = with_session(shared, Some(id), |s| s.with_terminal(|_| ()));
                if !active && !pane.bell {
                    pane.bell = true;
                    return self.redraw();
                }
                Control::Idle
            }
            SessionEvent::ClipboardStore(_) => {
                // OSC 52 (security rule S9): applied only for the active tab while the window
                // has the focus. Taking the text also lets the next copy send a new event.
                let text = with_session(shared, Some(id), Session::take_clipboard).flatten();
                if let Some(text) = text {
                    if active && osc52_accepted(self.focused) {
                        let copied = self.host.write_clipboard(window, &text);
                        debug!(len = text.len(), copied, "application copy applied");
                    } else {
                        debug!(
                            len = text.len(),
                            active,
                            "application copy dropped: tab in the background or window not focused"
                        );
                    }
                }
                Control::Idle
            }
            // Taken by `track_event`.
            SessionEvent::Progress(..) => Control::Idle,
            SessionEvent::Exited(_, status) => {
                let code = match status {
                    ExitStatus::Exited(code) => Some(code),
                    ExitStatus::Killed | ExitStatus::Failed(_) => None,
                };
                info!(
                    session = id.0,
                    kind = exit_kind(&status),
                    code,
                    "session ended"
                );
                // The pane closes with its shell and its sibling takes its place; a tab's last
                // pane closes the tab, as before panes.
                self.close_pane(window, tab_id, pane_id)
            }
        };
        if agent_changed {
            merge(control, self.redraw())
        } else {
            control
        }
    }

    /// A tab command from a shortcut or the test hook.
    fn run_tab_command(&mut self, window: &Window, command: Command) -> Control {
        match command {
            Command::NewTab => self.open_new_session(window),
            // The focused pane; a tab's last pane closes the tab (E12).
            Command::CloseTab => self.close_focused_pane(window),
            Command::NextTab => self.cycle_tab(window, true),
            Command::PrevTab => self.cycle_tab(window, false),
            Command::SplitAuto => self.split_pane(window, None),
            Command::SplitDown => self.split_pane(window, Some(SplitDir::Down)),
            Command::SplitRight => self.split_pane(window, Some(SplitDir::Right)),
            Command::FocusPane(dir) => self.move_focus(window, dir),
            Command::Copy | Command::Paste | Command::Scroll(_) => Control::Idle,
        }
    }

    /// `"DolfTerm.TestCommand"` (debug builds with `--test-host-dir` only): wParam 1 =
    /// `NewTab` (the New session view, like `Ctrl+Shift+T`), 2 = `CloseTab`, 3 = `NextTab`,
    /// 4 = `PrevTab`, 5 = write the sidebar rows to the test host's folder (debug builds only,
    /// `Terminal::dump_rows`), 6 = `SplitRight`, 7 = `SplitDown`, 8 to 11 = `FocusPane` left,
    /// right, up and down; anything else is ignored.
    fn on_test_command(&mut self, window: &Window, code: u32) -> Control {
        if !self.test_commands {
            return Control::Idle;
        }
        let command = match code {
            1 => Command::NewTab,
            2 => Command::CloseTab,
            3 => Command::NextTab,
            4 => Command::PrevTab,
            #[cfg(debug_assertions)]
            5 => {
                self.dump_rows();
                return Control::Idle;
            }
            6 => Command::SplitRight,
            7 => Command::SplitDown,
            8 => Command::FocusPane(FocusDir::Left),
            9 => Command::FocusPane(FocusDir::Right),
            10 => Command::FocusPane(FocusDir::Up),
            11 => Command::FocusPane(FocusDir::Down),
            _ => {
                debug!(code, "unknown test command ignored");
                return Control::Idle;
            }
        };
        debug!(code, "test command");
        self.run_tab_command(window, command)
    }
}

impl Terminal {
    /// Handles one window event.
    fn dispatch(&mut self, window: &Window, event: WindowEvent) -> Control {
        match event {
            WindowEvent::Key(key) => self.on_key(window, &key),
            WindowEvent::Text(ch) => self.on_text(ch),
            WindowEvent::Resized {
                width_px,
                height_px,
            } => self.on_resize(window, (width_px, height_px)),
            WindowEvent::Minimized => {
                // Nothing is drawn and the grid is kept until the window is restored.
                self.minimized = true;
                Control::Idle
            }
            WindowEvent::DpiChanged { dpi } => self.on_dpi(window, dpi),
            WindowEvent::Focus(focused) => self.on_focus(window, focused),
            WindowEvent::CloseRequested => self.on_close(),
            WindowEvent::Wake => self.on_wake(window),
            WindowEvent::Marker(mark) => {
                // Without `--metrics-dir` the message is ignored (security rule S3).
                if let Some(metrics) = self.metrics.as_mut() {
                    metrics.on_marker(mark, dolf_platform::metrics::qpc_ticks());
                }
                Control::Idle
            }
            WindowEvent::TestCommand(code) => self.on_test_command(window, code),
            WindowEvent::MouseDown { .. }
            | WindowEvent::MouseUp { .. }
            | WindowEvent::MouseMove { .. }
            | WindowEvent::Wheel { .. } => self.on_pointer(window, &event),
            // Capture or focus lost with buttons held (also when a paste dialog opens from a
            // press): forget the press, whose release the window drops, and release the buttons
            // the application saw pressed.
            WindowEvent::MouseCancel => {
                // A separator drag ends where it is, and its cursor goes.
                self.end_separator_drag(window);
                self.chrome.on_cancel();
                // A view's pressed button is drawn: it goes back to normal on the next frame.
                let view_pressed = self.tabs.active_mut().is_some_and(|tab| {
                    let usage = tab
                        .usage_mut()
                        .is_some_and(|usage| usage.view.pressed.take().is_some());
                    let view = tab
                        .new_session_mut()
                        .is_some_and(|view| view.pressed.take().is_some());
                    usage || view
                });
                let releases = match self.tabs.focused_pane_mut() {
                    Some(tab) => tab.pointer.cancel(),
                    None => Vec::new(),
                };
                let control = self.apply_pointer(window, releases);
                if view_pressed {
                    merge(control, self.redraw())
                } else {
                    control
                }
            }
            WindowEvent::KeyUp(key) => self.on_key_up(&key),
            WindowEvent::ImeComposition { text, cursor } => self.on_ime_composition(text, cursor),
            WindowEvent::ImeCommit(text) => self.on_ime_commit(&text),
            WindowEvent::ImeEnd => self.end_composition(),
            WindowEvent::MouseLeave => {
                let changed = self.chrome.on_leave().redraw;
                let view = self.view_pointer_left();
                self.chrome_changed(changed || view)
            }
            WindowEvent::CaptionHover(button) => {
                let changed = self.chrome.on_caption_hover(button);
                self.chrome_changed(changed)
            }
            WindowEvent::CaptionPressed(button) => {
                let changed = self.chrome.on_caption_pressed(button);
                self.chrome_changed(changed)
            }
            WindowEvent::Maximized(maximized) => {
                let changed = self.chrome.on_maximized(maximized);
                self.chrome_changed(changed)
            }
        }
    }
}

impl App for Terminal {
    fn event(&mut self, window: &Window, event: WindowEvent) -> Control {
        let woke = matches!(event, WindowEvent::Wake);
        let control = self.dispatch(window, event);
        // Any event may have changed an agent deadline or the spinner (a key, a minimize, the
        // sidebar toggled, a wake with output).
        self.sync_deadline(woke);
        control
    }

    fn frame(&mut self, window: &Window) -> Control {
        // The run loop waited on the frame-latency waitable before this call exactly when
        // `frame_waitable` returned it (no event runs in between). That wait took the swap
        // chain's only frame token, which only a `Present` gives back.
        if self.frame_waitable().is_some() {
            self.frame_token = true;
        }
        if std::mem::take(&mut self.ime_area_due) {
            self.place_ime(window);
        }
        if self.minimized {
            return Control::Idle;
        }
        let pad = padding_px(self.dpi);
        let (dpi, focused) = (self.dpi, self.focused);
        let state = self.chrome_state();
        // New session's model; its layout is computed while drawing (it measures text).
        let view = self
            .tabs
            .active()
            .and_then(Tab::new_session)
            .map(|v| v.model(&self.chrome.agents, focused));
        // Agent usage's layout, with its scroll clamped; its summary was computed when the range
        // or the filter changed, never here.
        let pane = self.chrome.layout().pane;
        let usage_layout: Option<UsageLayout> = self
            .tabs
            .active_mut()
            .and_then(Tab::usage_mut)
            .map(|usage| usage.layout(pane));
        let Some(gfx) = self.gfx.as_mut() else {
            return self.recover(window);
        };
        let Some(tab) = self.tabs.active() else {
            return Control::Idle;
        };
        let usage = tab.usage().zip(usage_layout.as_ref());
        // A terminal's panes, or nothing for a view (its pane is drawn by the UI layer).
        let term = tab.terminal();
        let panes = term.map_or_else(Vec::new, |t| pane_draws(t, focused, pad));
        // The lines between the panes, drawn by the UI layer.
        let separators = term.map_or_else(Vec::new, |t| separator_rects(t, &self.chrome));
        let grid_drawn = !panes.is_empty();
        let layout = self.chrome.layout();
        let mut laid: Option<NewSessionLayout> = None;
        let result = draw_and_present(
            &mut self.frame_token,
            gfx,
            |gfx| {
                if grid_drawn {
                    gfx.renderer.draw_panes(&gfx.gpu, &gfx.surface, &panes)?;
                }
                // The chrome over the grid; the target is never cleared in between.
                let ui = gfx.ui.draw(&gfx.gpu, &gfx.surface, dpi, |c| {
                    for &line in &separators {
                        c.fill_rect(line, PANE_SEPARATOR);
                    }
                    if !grid_drawn {
                        // A view: no grid was drawn, so the UI layer covers the whole target.
                        c.fill_rect(layout.client, BG);
                        if let Some(model) = &view {
                            let l = NewSessionLayout::compute(layout.pane, model, c);
                            draw_new_session(c, &l, model);
                            laid = Some(l);
                        }
                        if let Some((u, l)) = usage {
                            draw_usage(c, l, &u.summary, &u.data, &u.view);
                        }
                    }
                    draw_title_bar(c, layout, &state);
                    if state.sidebar_open {
                        draw_sidebar(c, layout, &state);
                    }
                });
                ui_layer_result(ui, grid_drawn, |err| gfx.is_lost(err))
            },
            |gfx| gfx.surface.present(),
        );
        if let (Some(l), Some(model)) = (laid, view)
            && let Some(v) = self.tabs.active_mut().and_then(Tab::new_session_mut)
        {
            v.drawn = Some((l, model));
        }
        match result {
            Ok(()) => {
                self.needs_frame = false;
                self.recoveries = 0;
                if let Some(metrics) = self.metrics.as_mut()
                    && let Err(err) = metrics
                        .on_present(Instant::now(), || dolf_platform::current_process_age().ok())
                {
                    warn!(kind = ?err.kind(), "metrics ready file not written");
                }
                Control::Idle
            }
            Err(err) => {
                self.on_render_error(&err);
                if self.gfx.is_none() {
                    self.recover(window)
                } else {
                    Control::Idle
                }
            }
        }
    }

    fn frame_waitable(&self) -> Option<isize> {
        // While minimised nothing is presented, and a token already taken must not be waited
        // for again: waiting would block until the next present, which never comes.
        if self.minimized || self.frame_token {
            return None;
        }
        // Fetched on every wait, so a recreated surface's handle is used at once.
        self.gfx.as_ref().map(|gfx| gfx.surface.waitable())
    }
}

#[cfg(test)]
mod state_path_tests {
    use super::{Options, state_path};
    use std::path::PathBuf;

    #[test]
    fn measurement_runs_have_no_state_file() {
        let user = state_path(&Options::default());
        assert!(user.is_some_and(|p| p.ends_with(r"DolfTerm\state.toml")));
        let metrics = Options {
            metrics_dir: Some(PathBuf::from(r"C:\m")),
            ..Options::default()
        };
        assert_eq!(state_path(&metrics), None);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn the_test_host_keeps_its_state_file_in_measurement_runs() {
        let both = Options {
            metrics_dir: Some(PathBuf::from(r"C:\m")),
            test_host_dir: Some(PathBuf::from(r"C:\h")),
            ..Options::default()
        };
        assert_eq!(state_path(&both), Some(PathBuf::from(r"C:\h\state.toml")));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn tests_never_use_the_users_state_file() {
        let state = Options {
            test_state_dir: Some(PathBuf::from(r"C:\s")),
            ..Options::default()
        };
        assert_eq!(state_path(&state), Some(PathBuf::from(r"C:\s\state.toml")));
        // The test host's folder wins, and a measurement run still has none.
        let host = Options {
            test_host_dir: Some(PathBuf::from(r"C:\h")),
            test_state_dir: Some(PathBuf::from(r"C:\s")),
            ..Options::default()
        };
        assert_eq!(state_path(&host), Some(PathBuf::from(r"C:\h\state.toml")));
        let metrics = Options {
            metrics_dir: Some(PathBuf::from(r"C:\m")),
            test_state_dir: Some(PathBuf::from(r"C:\s")),
            ..Options::default()
        };
        assert_eq!(state_path(&metrics), None);
    }
}

#[cfg(test)]
mod frame_token_tests {
    use super::{RenderError, draw_and_present, ui_layer_result};

    #[test]
    fn a_failed_ui_layer_still_presents_the_grid_unless_the_device_is_lost() {
        assert!(ui_layer_result(Ok(()), true, |_| unreachable!()).is_ok());
        // Not a device loss: the frame goes on, so the grid is presented.
        assert!(ui_layer_result(Err(RenderError::Hresult(0x8007_000E)), true, |_| false).is_ok());
        assert!(ui_layer_result(Err(RenderError::FontUnavailable), true, |_| false).is_ok());
        // A device loss still fails the frame, so the graphics are recreated.
        for grid in [true, false] {
            assert!(matches!(
                ui_layer_result(Err(RenderError::DeviceLost), grid, |_| true),
                Err(RenderError::DeviceLost)
            ));
            assert!(matches!(
                ui_layer_result(Err(RenderError::Hresult(0x887A_0005)), grid, |_| true),
                Err(RenderError::Hresult(0x887A_0005))
            ));
        }
    }

    #[test]
    fn a_failed_ui_layer_over_a_view_presents_nothing() {
        // A view has no grid: the back buffer holds nothing of this frame, so it is not
        // presented (the window keeps the last frame, and the next one draws again).
        assert!(ui_layer_result(Ok(()), false, |_| unreachable!()).is_ok());
        assert!(matches!(
            ui_layer_result(Err(RenderError::Hresult(0x8007_000E)), false, |_| false),
            Err(RenderError::Hresult(0x8007_000E))
        ));
        assert!(matches!(
            ui_layer_result(Err(RenderError::FontUnavailable), false, |_| false),
            Err(RenderError::FontUnavailable)
        ));
    }

    #[test]
    fn a_presented_frame_gives_the_token_back() {
        let mut token = true;
        let r: Result<(), ()> = draw_and_present(&mut token, &mut (), |()| Ok(()), |()| Ok(()));
        assert_eq!(r, Ok(()));
        assert!(!token);
    }

    #[test]
    fn a_failed_draw_keeps_the_token() {
        let mut token = true;
        let mut presented = false;
        let r = draw_and_present(
            &mut token,
            &mut presented,
            |_| Err("draw"),
            |p| {
                *p = true;
                Ok(())
            },
        );
        assert_eq!(r, Err("draw"));
        assert!(!presented);
        assert!(token, "nothing was presented, so the token is still held");
    }

    #[test]
    fn a_failed_present_keeps_the_token() {
        // A Present that fails (and is not a device loss, so the swap chain is kept) may not
        // have given the token back; the next frame must not wait for a signal that may never
        // come.
        let mut token = true;
        let r = draw_and_present(&mut token, &mut (), |()| Ok(()), |()| Err("present"));
        assert_eq!(r, Err("present"));
        assert!(token, "the next frame would wait on the waitable");
    }
}
