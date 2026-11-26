//! The window app: one window with one terminal session drawn by the GPU grid renderer.
//!
//! Threads (ARCHITECTURE.md §5.2, spec §5.2):
//! - the UI thread owns the window, the renderer and the pane, and blocks at idle;
//! - a starter thread resolves the shell and spawns the session while the UI thread creates the
//!   GPU objects, then wakes the UI;
//! - a forwarder thread moves the session events from their channel to a queue and wakes the UI;
//! - on close, a closer thread runs the bounded `SessionManager::close_all`.
//!
//! The session manager lives in [`Shared`], outside the UI thread's stack, so that `main` can
//! close every session even after a panic in the UI thread (security rule S7).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use dolf_config::{ClipboardSetting, Config};
use dolf_render::{
    CellMetrics, FontSpec, Gpu, GpuPreference, GridRenderer, RenderError, Surface, TextSystem,
};
use dolf_session::{
    ExitStatus, Session, SessionError, SessionEvent, SessionId, SessionManager, SessionSpec,
};
use dolf_term::{ClipboardPolicy, GridSize, KeyEvent, TerminalConfig};
use dolf_ui::{
    Composition, PointerController, TerminalPane, grid_for, overlay_composition, padding_px,
};
use dolf_window::{
    App, Control, Waker, Window, WindowError, WindowEvent, WindowOptions, wheel_scroll_lines,
};
use tracing::{debug, info, warn};

use crate::Options;
use crate::host::{Host, RealHost, osc52_accepted};
use crate::metrics::Recorder;
use crate::shell::{self, ShellError};

// A child of this module, so that it reaches the private state of [`Terminal`].
#[path = "input.rs"]
mod input;

/// Window title until the shell sets one, and after it resets it.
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
    /// The sessions; the closer thread takes the manager to close it.
    sessions: Mutex<Option<SessionManager>>,
    /// Set once by the starter thread.
    started: Mutex<Option<Result<SessionId, StartError>>>,
    /// Session events waiting for the UI thread.
    events: Mutex<VecDeque<SessionEvent>>,
    /// Starter and closer threads, joined by [`Shared::shutdown`] (both are bounded).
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
        let threads = std::mem::take(&mut *lock(&self.threads));
        for handle in threads {
            let _ = handle.join();
        }
        let manager = lock(&self.sessions).take();
        if let Some(mut manager) = manager {
            manager.close_all();
        }
    }

    fn keep(&self, handle: JoinHandle<()>) {
        lock(&self.threads).push(handle);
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
}

impl Gfx {
    fn new(hwnd: isize, size: (u32, u32), text: &TextSystem, dpi: u32) -> Result<Gfx, RenderError> {
        let gpu = Gpu::new(GpuPreference::Hardware)?;
        let surface = Surface::for_window(&gpu, hwnd, size.0, size.1)?;
        let renderer = GridRenderer::new(&gpu, text, FontSpec::terminal(dpi))?;
        Ok(Gfx {
            gpu,
            surface,
            renderer,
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
        custom_frame: false,
        icon_resource: Some(1),
    })?;
    let waker = window.waker();
    let dpi = window.dpi();
    let client = window.client_size_px();
    let text = TextSystem::new().map_err(Fatal::Graphics)?;
    // DirectWrite metrics are cheap; the GPU device is the slow part and is created while the
    // shell starts.
    let grid = text
        .cell_metrics(&FontSpec::terminal(dpi))
        .ok()
        .and_then(|cell| grid_for(client, cell, padding_px(dpi)))
        .unwrap_or_else(|| GridSize::new(FALLBACK_GRID.0, FALLBACK_GRID.1));

    let (tx, rx) = mpsc::channel();
    spawn_forwarder(shared, rx, &waker)?;
    let terminal = TerminalConfig {
        scrollback_lines: config.scrollback_lines,
        clipboard: match config.clipboard {
            ClipboardSetting::Disabled => ClipboardPolicy::Disabled,
            ClipboardSetting::CopyOnly => ClipboardPolicy::CopyOnly,
        },
    };
    let starter = {
        let shared = Arc::clone(shared);
        let waker = waker.clone();
        let config = config.clone();
        thread::Builder::new()
            .name("dolf-start".into())
            .spawn(move || {
                let result = start_session(&config, grid, terminal, tx);
                let started = match result {
                    Ok((manager, id)) => {
                        *lock(&shared.sessions) = Some(manager);
                        Ok(id)
                    }
                    Err(err) => Err(err),
                };
                *lock(&shared.started) = Some(started);
                waker.wake();
            })
            .map_err(|e| thread_error(&e))?
    };
    shared.keep(starter);
    #[cfg(debug_assertions)]
    if let Some(after) = options.test_panic_after {
        arm_test_panic(shared, &waker, after)?;
    }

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
        pane: TerminalPane::new(grid),
        keyboard: input::Keyboard::default(),
        composition: None,
        ime_anchor: None,
        ime_area_due: false,
        pointer: PointerController::new(wheel_scroll_lines()),
        host: host(options),
        session: None,
        spawn_grid: grid,
        pending_keys: Vec::new(),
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
    };
    app.relayout(client);
    // The first frame (the empty grid) is drawn without waiting for the session.
    waker.wake();
    dolf_window::run(&window, &mut app)?;
    app.fatal.map_or(Ok(()), Err)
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

fn start_session(
    config: &Config,
    grid: GridSize,
    terminal: TerminalConfig,
    events: mpsc::Sender<SessionEvent>,
) -> Result<(SessionManager, SessionId), StartError> {
    let (program, args) = shell::resolve(config)?;
    let mut manager = SessionManager::new(events);
    let id = manager.spawn(SessionSpec {
        program,
        args,
        cwd: shell::starting_directory(config),
        size: grid,
        terminal,
    })?;
    Ok((manager, id))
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
    pane: TerminalPane,
    /// The VT and win32-input-mode key translators.
    keyboard: input::Keyboard,
    /// The IME's provisional text, drawn over every rendered frame while it lasts (S13: never
    /// sent, never logged).
    composition: Option<Composition>,
    /// The cell (`row`, `col`) where the composition is drawn, once rendered.
    ime_anchor: Option<(u16, u16)>,
    /// The IME windows must be moved to `ime_anchor` (done on the next frame).
    ime_area_due: bool,
    /// Selection, mouse reporting and wheel scrolling from the pointer events.
    pointer: PointerController,
    /// The clipboard and the dialogs.
    host: Box<dyn Host>,
    /// Set once the starter thread delivered the session.
    session: Option<SessionId>,
    /// The grid the session was spawned with.
    spawn_grid: GridSize,
    /// Keys typed before the session existed.
    pending_keys: Vec<KeyEvent>,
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

/// `Exit` wins over `Redraw`, which wins over `Idle`.
fn merge(a: Control, b: Control) -> Control {
    match (a, b) {
        (Control::Exit, _) | (_, Control::Exit) => Control::Exit,
        (Control::Redraw, _) | (_, Control::Redraw) => Control::Redraw,
        (Control::Idle, Control::Idle) => Control::Idle,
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

    /// Client pixel of the top-left corner of the first cell: for now the terminal pane is the
    /// whole client area, so it is the padding on both axes.
    fn terminal_origin(&self) -> (f32, f32) {
        let pad = padding_px(self.dpi);
        (pad, pad)
    }

    /// Recomputes the grid for `client_px` (for now the terminal pane is the whole client area)
    /// and resizes the session if it changed.
    fn relayout(&mut self, client_px: (u32, u32)) {
        let Some(cell) = self.metrics() else {
            return;
        };
        if let Some(grid) = self.pane.on_layout(client_px, cell, self.dpi) {
            debug!(cols = grid.cols, rows = grid.rows, "grid changed");
            self.resize_session(grid);
        }
    }

    fn resize_session(&self, grid: GridSize) {
        if let Some(Err(err)) = with_session(&self.shared, self.session, |s| s.resize(grid)) {
            debug!(error = %err, "session resize not applied");
        }
    }

    /// Runs `f` on the terminal of the current session, if there is one.
    fn with_terminal<R>(&self, f: impl FnOnce(&mut dolf_term::Terminal) -> R) -> Option<R> {
        with_session(&self.shared, self.session, |s| s.with_terminal(f))
    }

    /// Renders the terminal into the pane's frame again (after a selection or scroll change)
    /// and asks for a frame.
    fn refresh(&mut self) -> Control {
        self.render();
        self.redraw()
    }

    /// Renders the terminal into the pane's frame, with the IME composition (if any) drawn at
    /// the cursor on top.
    fn render(&mut self) {
        let frame = self.pane.frame_mut();
        let live_cursor = with_session(&self.shared, self.session, |s| {
            s.with_terminal(|t| {
                t.render_into(frame);
                let at = t.cursor();
                (at.row, at.col)
            })
        });
        let (Some(composition), Some(live_cursor)) = (&self.composition, live_cursor) else {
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
                self.relayout(size);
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

    fn on_resize(&mut self, client_px: (u32, u32)) -> Control {
        self.minimized = false;
        let result = match &mut self.gfx {
            Some(gfx) => gfx.surface.resize(&gfx.gpu, client_px.0, client_px.1),
            None => Ok(()),
        };
        if let Err(err) = result {
            self.on_render_error(&err);
        }
        self.relayout(client_px);
        self.redraw()
    }

    fn on_dpi(&mut self, window: &Window, dpi: u32) -> Control {
        self.dpi = dpi;
        self.ime_area_due = self.composition.is_some();
        let result = match &mut self.gfx {
            Some(gfx) => gfx
                .renderer
                .set_font(&gfx.gpu, &self.text, FontSpec::terminal(dpi)),
            None => Ok(()),
        };
        if let Err(err) = result {
            self.on_render_error(&err);
        }
        self.relayout(window.client_size_px());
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
        if self.session.is_none() {
            // Not started yet: `main` waits for the starter and closes what it started.
            return Control::Exit;
        }
        info!("close requested; closing the session");
        let _ = with_session(&self.shared, self.session, Session::begin_close);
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

    fn on_started(&mut self, id: SessionId) {
        debug!(session = id.0, "session started");
        self.session = Some(id);
        if self.pane.grid() != self.spawn_grid {
            self.resize_session(self.pane.grid());
        }
        for key in std::mem::take(&mut self.pending_keys) {
            self.send_key(key, None);
        }
    }

    fn on_wake(&mut self, window: &Window) -> Control {
        #[cfg(debug_assertions)]
        assert!(
            !self.shared.panic_now.load(Ordering::SeqCst),
            "test panic requested with --test-panic-after-ms"
        );
        let started = lock(&self.shared.started).take();
        match started {
            Some(Ok(id)) => self.on_started(id),
            Some(Err(err)) => {
                self.fatal = Some(Fatal::Start(err));
                return Control::Exit;
            }
            None => {}
        }
        std::mem::swap(&mut self.inbox, &mut *lock(&self.shared.events));
        let mut control = Control::Idle;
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
        if self.needs_frame {
            control = merge(control, Control::Redraw);
        }
        control
    }

    fn on_session_event(&mut self, window: &Window, event: SessionEvent) -> Control {
        let current = self.session;
        let ours = |id: SessionId| Some(id) == current;
        match event {
            SessionEvent::Output(id) if ours(id) => {
                self.render();
                if let Some(metrics) = self.metrics.as_mut() {
                    metrics.on_output(Instant::now());
                }
                self.redraw()
            }
            SessionEvent::TitleChanged(id, _) | SessionEvent::TitleReset(id) if ours(id) => {
                // The current title (already sanitised by the terminal); reading it also
                // acknowledges the event.
                let title = with_session(&self.shared, self.session, |s| {
                    s.with_terminal(|t| t.title().map(str::to_owned))
                })
                .flatten();
                window.set_title(title.as_deref().filter(|t| !t.is_empty()).unwrap_or(TITLE));
                Control::Idle
            }
            SessionEvent::Bell(id) if ours(id) => {
                // No bell indicator in 3.1; acknowledge so later bells are reported.
                let _ = with_session(&self.shared, self.session, |s| s.with_terminal(|_| ()));
                Control::Idle
            }
            SessionEvent::ClipboardStore(id) if ours(id) => {
                // OSC 52 (security rule S9): applied only while the window has the focus.
                let text =
                    with_session(&self.shared, self.session, Session::take_clipboard).flatten();
                if let Some(text) = text {
                    if osc52_accepted(self.focused) {
                        let copied = self.host.write_clipboard(window, &text);
                        debug!(len = text.len(), copied, "application copy applied");
                    } else {
                        debug!(
                            len = text.len(),
                            "application copy dropped: window not focused"
                        );
                    }
                }
                Control::Idle
            }
            SessionEvent::Exited(id, status) if ours(id) => {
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
                Control::Exit
            }
            _ => Control::Idle,
        }
    }
}

impl App for Terminal {
    fn event(&mut self, window: &Window, event: WindowEvent) -> Control {
        match event {
            WindowEvent::Key(key) => self.on_key(window, &key),
            WindowEvent::Text(ch) => self.on_text(ch),
            WindowEvent::Resized {
                width_px,
                height_px,
            } => self.on_resize((width_px, height_px)),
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
            WindowEvent::MouseDown { .. }
            | WindowEvent::MouseUp { .. }
            | WindowEvent::MouseMove { .. }
            | WindowEvent::Wheel { .. } => self.on_pointer(window, &event),
            // Capture or focus lost with buttons held (also when a paste dialog opens from a
            // press): forget the press, whose release the window drops, and release the buttons
            // the application saw pressed.
            WindowEvent::MouseCancel => {
                let releases = self.pointer.cancel();
                self.apply_pointer(window, releases)
            }
            WindowEvent::KeyUp(key) => self.on_key_up(&key),
            WindowEvent::ImeComposition { text, cursor } => self.on_ime_composition(text, cursor),
            WindowEvent::ImeCommit(text) => self.on_ime_commit(&text),
            WindowEvent::ImeEnd => self.end_composition(),
            // Only a custom-frame window sends these, and this one has the system frame.
            WindowEvent::CaptionHover(_)
            | WindowEvent::CaptionPressed(_)
            | WindowEvent::Maximized(_) => Control::Idle,
        }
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
        let origin = self.terminal_origin();
        let Some(gfx) = self.gfx.as_mut() else {
            return self.recover(window);
        };
        let (frame, focused) = (self.pane.frame(), self.focused);
        let result = draw_and_present(
            &mut self.frame_token,
            gfx,
            |gfx| {
                gfx.renderer
                    .draw(&gfx.gpu, &gfx.surface, frame, origin, focused)
            },
            |gfx| gfx.surface.present(),
        );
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
mod frame_token_tests {
    use super::draw_and_present;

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
