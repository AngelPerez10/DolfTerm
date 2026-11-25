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
use dolf_term::{
    ClipboardPolicy, GridSize, InputModes, KeyEvent, Modifiers, Scroll, Side, TerminalConfig,
    encode_focus, encode_mouse, encode_paste,
};
use dolf_ui::{
    CellHit, Command, KeyTranslator, PastePlan, PointerAction, PointerContext, PointerController,
    TerminalPane, cell_at, grid_for, padding_px, plan_paste, shortcut,
};
use dolf_window::{
    App, Control, Waker, Window, WindowError, WindowEvent, WindowOptions, wheel_scroll_lines,
};
use tracing::{debug, info, warn};

use crate::Options;
use crate::host::{
    ClipboardRead, Host, RealHost, clears_selection_after_copy, osc52_accepted,
    right_click_accepted,
};
use crate::metrics::Recorder;
use crate::shell::{self, ShellError};

/// Window title until the shell sets one, and after it resets it.
const TITLE: &str = "DolfTerm";
/// Initial client area (spec: 1280x800 DIP).
const CLIENT_DIP: (u32, u32) = (1280, 800);
/// Grid used when the font metrics are not available yet.
const FALLBACK_GRID: (u16, u16) = (80, 24);
/// Keys typed before the session runs are kept, up to this many.
const MAX_PENDING_KEYS: usize = 4096;
/// Graphics recoveries without a successful present before the app gives up.
const MAX_GPU_RECOVERIES: u32 = 3;
/// Title of the paste dialogs.
const PASTE_TITLE: &str = "Paste";
/// Body of the paste notice when the text exceeds `MAX_PASTE_BYTES`.
const PASTE_TOO_LARGE: &str = "The clipboard text is too large to paste (limit 4 MiB).";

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
        keys: KeyTranslator::default(),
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
    keys: KeyTranslator,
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

/// The body of the paste confirmation (security rule S8). `lines` of 0 or 1 is a single line
/// that ends with a line break.
fn confirm_body(lines: usize, preview: &str) -> String {
    if lines <= 1 {
        format!(
            "Paste this line? It ends with a line break, so it runs as soon as it is pasted.\n\n{preview}"
        )
    } else {
        format!(
            "Paste {lines} lines? Each one runs as a command as soon as it is pasted.\n\n{preview}"
        )
    }
}

/// The plan for pasting `text` and the bytes the paste writes, both from the same `modes`
/// (security rule S8): what is confirmed, or needs no confirmation because it is bracketed, is
/// exactly what is sent. The bytes are empty unless the plan is `Send` or `Confirm`.
fn prepare_paste(text: &str, modes: InputModes) -> (PastePlan, Vec<u8>) {
    let plan = plan_paste(text, modes.bracketed_paste);
    let bytes = match plan {
        PastePlan::Send | PastePlan::Confirm { .. } => encode_paste(text, modes),
        PastePlan::TooLarge { .. } | PastePlan::Nothing => Vec::new(),
    };
    (plan, bytes)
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

    /// Recomputes the grid for `client_px` and resizes the session if it changed.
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

    /// Sends `key` to the session (or keeps it until the session starts). A key typed at `typed`
    /// and sent at once is timed for `--metrics-dir`. A key for the session first clears the
    /// selection and brings the view back to the live screen. `false` if the key was dropped.
    fn send_key(&mut self, key: KeyEvent, typed: Option<Instant>) -> bool {
        if self.session.is_none() {
            if self.pending_keys.len() < MAX_PENDING_KEYS {
                self.pending_keys.push(key);
                return true;
            }
            debug!("key dropped: the session has not started yet");
            return false;
        }
        self.snap_to_input();
        match with_session(&self.shared, self.session, |s| s.send_key(&key)) {
            Some(Err(SessionError::InputBackpressure)) => {
                debug!("input queue full; key dropped");
                false
            }
            Some(Err(err @ SessionError::Spawn(_))) => {
                debug!(error = %err, "key not sent");
                false
            }
            Some(Ok(())) => {
                if let (Some(metrics), Some(at)) = (self.metrics.as_mut(), typed) {
                    metrics.on_key(at);
                }
                true
            }
            Some(Err(SessionError::Closed)) | None => false,
        }
    }

    /// Runs `f` on the terminal of the current session, if there is one.
    fn with_terminal<R>(&self, f: impl FnOnce(&mut dolf_term::Terminal) -> R) -> Option<R> {
        with_session(&self.shared, self.session, |s| s.with_terminal(f))
    }

    /// Renders the terminal into the pane's frame again (after a selection or scroll change)
    /// and asks for a frame.
    fn refresh(&mut self) -> Control {
        let frame = self.pane.frame_mut();
        let _ = with_session(&self.shared, self.session, |s| {
            s.with_terminal(|t| t.render_into(frame));
        });
        self.redraw()
    }

    /// `Redraw` while a frame is owed (some handler changed what is shown), else `Idle`.
    fn pending_frame(&self) -> Control {
        if self.needs_frame {
            Control::Redraw
        } else {
            Control::Idle
        }
    }

    /// Before input reaches the application (a key or a paste): clears the selection and
    /// scrolls the view back to the live screen, redrawing if either was visible.
    fn snap_to_input(&mut self) {
        let changed = self.with_terminal(|t| {
            let shown = t.has_selection() || t.display_offset() != 0;
            t.clear_selection();
            if t.display_offset() != 0 {
                t.scroll(Scroll::Bottom);
            }
            shown
        });
        if changed == Some(true) {
            self.refresh();
        }
    }

    /// Writes bytes the terminal produced for the application (mouse or focus reports).
    fn write_report(&self, bytes: Vec<u8>) {
        if let Some(Err(err)) = with_session(&self.shared, self.session, |s| s.write(bytes)) {
            debug!(error = %err, "report not sent");
        }
    }

    /// Runs a keyboard shortcut.
    fn run_command(&mut self, window: &Window, command: Command) -> Control {
        match command {
            Command::Copy => self.copy(window, true),
            Command::Paste => self.paste(window),
            Command::Scroll(scroll) => {
                if self.with_terminal(|t| t.scroll(scroll)).is_some() {
                    self.refresh()
                } else {
                    Control::Idle
                }
            }
        }
    }

    /// Copies the selection to the clipboard. An explicit copy (a shortcut or a right-click)
    /// that reached the clipboard, or whose selection holds no text, also clears the selection;
    /// copy-on-select (`explicit == false`) and a failed copy keep it highlighted.
    fn copy(&mut self, window: &Window, explicit: bool) -> Control {
        let text = self
            .with_terminal(|t| {
                if t.has_selection() {
                    t.selection_text()
                } else {
                    None
                }
            })
            .flatten();
        let Some(text) = text else {
            debug!("nothing selected to copy");
            return Control::Idle;
        };
        let copied = !text.is_empty() && self.host.write_clipboard(window, &text);
        debug!(len = text.len(), copied, "selection copied");
        if clears_selection_after_copy(explicit, text.is_empty(), copied)
            && self
                .with_terminal(dolf_term::Terminal::clear_selection)
                .is_some()
        {
            return self.refresh();
        }
        Control::Idle
    }

    /// Pastes the clipboard text (security rule S8): a text with a line break that the
    /// application would not receive as a bracketed paste is confirmed first, and one over
    /// `MAX_PASTE_BYTES` is refused with a notice.
    fn paste(&mut self, window: &Window) -> Control {
        if self.session.is_none() {
            debug!("paste ignored: the session has not started yet");
            return Control::Idle;
        }
        let text = match self.host.read_clipboard(window) {
            ClipboardRead::Text(text) => text,
            ClipboardRead::Empty => {
                debug!("nothing to paste: the clipboard has no text");
                return Control::Idle;
            }
            ClipboardRead::TooLarge => {
                debug!("paste refused: the clipboard text is too large");
                self.host.notify(window, PASTE_TITLE, PASTE_TOO_LARGE);
                return Control::Idle;
            }
            ClipboardRead::Unavailable => {
                debug!("nothing pasted: the clipboard is unavailable");
                return Control::Idle;
            }
        };
        // One read of the modes: the plan (confirm or not) and the bytes come from it, so an
        // application that turns bracketed paste off meanwhile cannot get an unconfirmed
        // multi-line paste.
        let modes = self.with_terminal(|t| t.input_modes()).unwrap_or_default();
        let (plan, bytes) = prepare_paste(&text, modes);
        match plan {
            PastePlan::Send => self.send_paste(bytes),
            PastePlan::Confirm { lines, preview } => {
                let body = confirm_body(lines, &preview);
                if self.host.confirm(window, PASTE_TITLE, &body) {
                    self.send_paste(bytes)
                } else {
                    debug!(lines, "paste cancelled");
                    Control::Idle
                }
            }
            PastePlan::TooLarge { bytes } => {
                debug!(bytes, "paste refused: too large");
                self.host.notify(window, PASTE_TITLE, PASTE_TOO_LARGE);
                Control::Idle
            }
            PastePlan::Nothing => {
                debug!(len = text.len(), "nothing to paste after sanitizing");
                Control::Idle
            }
        }
    }

    /// Writes an encoded paste (from [`prepare_paste`]) after returning to the live screen.
    fn send_paste(&mut self, bytes: Vec<u8>) -> Control {
        self.snap_to_input();
        let len = bytes.len();
        match with_session(&self.shared, self.session, |s| s.write(bytes)) {
            Some(Ok(())) => debug!(len, "pasted"),
            Some(Err(err)) => debug!(error = %err, len, "paste not sent"),
            None => {}
        }
        self.pending_frame()
    }

    /// What the pointer controller needs to know about the terminal now.
    fn pointer_context(&self) -> PointerContext {
        let (modes, has_selection) = self
            .with_terminal(|t| (t.mouse_modes(), t.has_selection()))
            .unwrap_or_default();
        PointerContext {
            modes,
            has_selection,
            rows: self.pane.grid().rows,
        }
    }

    /// The cell under the client point (`x`, `y`).
    fn hit(&self, x: i32, y: i32) -> CellHit {
        match self.metrics() {
            Some(cell) => cell_at((x, y), cell, padding_px(self.dpi), self.pane.grid()),
            None => CellHit {
                row: 0,
                col: 0,
                side: Side::Left,
            },
        }
    }

    /// Handles a mouse button, move or wheel event.
    fn on_pointer(&mut self, window: &Window, event: &WindowEvent) -> Control {
        let ctx = self.pointer_context();
        let actions = match *event {
            WindowEvent::MouseDown {
                button,
                x,
                y,
                mods,
                clicks,
            } => {
                let at = self.hit(x, y);
                self.pointer.on_down(button, at, mods, clicks, &ctx)
            }
            WindowEvent::MouseUp { button, x, y, mods } => {
                let at = self.hit(x, y);
                self.pointer.on_up(button, at, mods, &ctx)
            }
            WindowEvent::MouseMove {
                x,
                y,
                mods,
                buttons,
            } => {
                let at = self.hit(x, y);
                self.pointer.on_move(at, mods, buttons, &ctx)
            }
            WindowEvent::Wheel { x, y, mods, delta } => {
                // Read on every wheel event, so a change of the Windows setting applies at once.
                self.pointer.set_wheel(wheel_scroll_lines());
                let at = self.hit(x, y);
                self.pointer.on_wheel(delta, at, mods, &ctx)
            }
            _ => Vec::new(),
        };
        self.apply_pointer(window, actions)
    }

    fn apply_pointer(&mut self, window: &Window, actions: Vec<PointerAction>) -> Control {
        let mut changed = false;
        let mut control = Control::Idle;
        for action in actions {
            match action {
                PointerAction::StartSelection {
                    row,
                    col,
                    side,
                    kind,
                } => {
                    changed |= self
                        .with_terminal(|t| {
                            let at = t.viewport_point(row, col);
                            t.start_selection(at, side, kind);
                        })
                        .is_some();
                }
                PointerAction::ExtendSelection { row, col, side } => {
                    changed |= self
                        .with_terminal(|t| {
                            let to = t.viewport_point(row, col);
                            t.update_selection(to, side);
                        })
                        .is_some();
                }
                // Copy-on-select: the selection stays highlighted.
                PointerAction::FinishSelection => {
                    control = merge(control, self.copy(window, false));
                }
                PointerAction::ClearSelection => {
                    changed |= self
                        .with_terminal(dolf_term::Terminal::clear_selection)
                        .is_some();
                }
                // Security rule S11: a real click on an inactive window activates it first, so
                // only a click posted to a background window arrives without the focus.
                PointerAction::CopyOrPaste if !right_click_accepted(self.focused) => {
                    debug!("right-click copy or paste ignored: window not focused");
                }
                PointerAction::CopyOrPaste => {
                    let selected = self.with_terminal(|t| t.has_selection()).unwrap_or(false);
                    let done = if selected {
                        self.copy(window, true)
                    } else {
                        self.paste(window)
                    };
                    control = merge(control, done);
                }
                PointerAction::Report(report) => {
                    let bytes = self
                        .with_terminal(|t| encode_mouse(&report, t.mouse_modes()))
                        .flatten();
                    if let Some(bytes) = bytes {
                        self.write_report(bytes);
                    }
                }
                PointerAction::Scroll(scroll) => {
                    changed |= self.with_terminal(|t| t.scroll(scroll)).is_some();
                }
                PointerAction::Keys { key, count } => {
                    let key = KeyEvent {
                        key,
                        mods: Modifiers::default(),
                        vk: 0,
                        scan: 0,
                    };
                    for _ in 0..count {
                        if !self.send_key(key, None) {
                            break;
                        }
                    }
                }
            }
        }
        if changed {
            control = merge(control, self.refresh());
        }
        merge(control, self.pending_frame())
    }

    fn on_focus(&mut self, window: &Window, focused: bool) -> Control {
        self.focused = focused;
        let mut control = Control::Idle;
        if !focused {
            self.keys.reset();
            // The buttons the application saw pressed are released before the focus-out report.
            let releases = self.pointer.cancel();
            control = self.apply_pointer(window, releases);
        }
        let report = self
            .with_terminal(|t| encode_focus(focused, t.mouse_modes()))
            .flatten();
        if let Some(bytes) = report {
            self.write_report(bytes.to_vec());
        }
        merge(control, self.redraw())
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
                let frame = self.pane.frame_mut();
                let _ = with_session(&self.shared, self.session, |s| {
                    s.with_terminal(|t| t.render_into(frame));
                });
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
            WindowEvent::Key(key) => {
                let typed = self.metrics.is_some().then(Instant::now);
                let selected = self.with_terminal(|t| t.has_selection()).unwrap_or(false);
                if let Some(command) = shortcut(&key, selected) {
                    self.keys.consumed();
                    return self.run_command(window, command);
                }
                if let Some(key) = self.keys.on_key(&key) {
                    self.send_key(key, typed);
                }
                self.pending_frame()
            }
            WindowEvent::Text(ch) => {
                let typed = self.metrics.is_some().then(Instant::now);
                if let Some(key) = self.keys.on_text(ch) {
                    self.send_key(key, typed);
                }
                self.pending_frame()
            }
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
            // Wired in milestone 3.2b (win32-input-mode key-ups and IME composition).
            WindowEvent::KeyUp(_)
            | WindowEvent::ImeComposition { .. }
            | WindowEvent::ImeCommit(_)
            | WindowEvent::ImeEnd => Control::Idle,
        }
    }

    fn frame(&mut self, window: &Window) -> Control {
        // The run loop waited on the frame-latency waitable before this call exactly when
        // `frame_waitable` returned it (no event runs in between). That wait took the swap
        // chain's only frame token, which only a `Present` gives back.
        if self.frame_waitable().is_some() {
            self.frame_token = true;
        }
        if self.minimized {
            return Control::Idle;
        }
        let pad = padding_px(self.dpi);
        let Some(gfx) = self.gfx.as_mut() else {
            return self.recover(window);
        };
        let (frame, focused) = (self.pane.frame(), self.focused);
        let result = draw_and_present(
            &mut self.frame_token,
            gfx,
            |gfx| {
                gfx.renderer
                    .draw(&gfx.gpu, &gfx.surface, frame, (pad, pad), focused)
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
mod paste_dialog_tests {
    use super::{confirm_body, prepare_paste};
    use dolf_term::InputModes;
    use dolf_ui::PastePlan;

    #[test]
    fn the_paste_is_encoded_with_the_modes_it_was_planned_with() {
        let bracketed = InputModes {
            bracketed_paste: true,
            ..InputModes::default()
        };
        let (plan, bytes) = prepare_paste("a\nb", bracketed);
        assert_eq!(plan, PastePlan::Send);
        assert_eq!(bytes, b"\x1b[200~a\rb\x1b[201~");
        // Without bracketed paste the same text is confirmed, and sends exactly what was shown.
        let (plan, bytes) = prepare_paste("a\nb", InputModes::default());
        assert!(
            matches!(plan, PastePlan::Confirm { lines: 2, .. }),
            "{plan:?}"
        );
        assert_eq!(bytes, b"a\rb");
        let (plan, bytes) = prepare_paste("\u{1b}", InputModes::default());
        assert_eq!(plan, PastePlan::Nothing);
        assert_eq!(bytes, b"");
    }

    #[test]
    fn a_single_line_is_never_called_zero_lines() {
        let single = "Paste this line? It ends with a line break, so it runs as soon as it is \
                      pasted.\n\ndir";
        assert_eq!(confirm_body(1, "dir"), single);
        assert_eq!(confirm_body(0, "dir"), single);
        assert_eq!(
            confirm_body(2, "a\nb"),
            "Paste 2 lines? Each one runs as a command as soon as it is pasted.\n\na\nb"
        );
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
