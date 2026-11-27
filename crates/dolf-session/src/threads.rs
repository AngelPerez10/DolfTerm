//! The per-session threads (ARCHITECTURE.md §4.3, §5.2, §5.3).
//!
//! - `dolf-reader-<id>` drains the pseudoconsole output into the terminal. It never blocks on
//!   anything but the pipe until EOF, so `ClosePseudoConsole` can always complete.
//! - `dolf-waiter-<id>` waits for the child process to exit.
//! - `dolf-control-<id>` owns the `Pty` and the `PtyWriter`: input, resize, synchronized-update
//!   deadlines and the close sequence. It is the only thread that finishes the session.
//! - `dolf-killer-<id>` is spawned by the control thread on close: it terminates the process if
//!   it is still alive after [`CLOSE_GRACE`].
//!
//! Logs carry only session ids, lengths, states and error codes (§4.5).

use std::any::Any;
use std::io::{self, ErrorKind, Read, Write};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dolf_conpty::{ProcessHandle, Pty, PtyReader, PtySize, PtyWriter};
use dolf_term::{GridSize, ProgressReport, Terminal, TerminalEvent};

use crate::event::{ExitStatus, SessionEvent, SessionId, SessionState};
use crate::session::{CLOSE_GRACE, READ_CHUNK};

const READER_STACK: usize = 256 * 1024;
const CONTROL_STACK: usize = 128 * 1024;
const WAITER_STACK: usize = 64 * 1024;
const KILLER_STACK: usize = 64 * 1024;

/// `Shared::logged_state` before any OSC 9;4 (valid states are 0-4).
const NO_STATE: u8 = u8::MAX;

/// Messages to the control thread.
pub(crate) enum Control {
    /// Bytes for the child: user input or terminal responses.
    Write(Vec<u8>),
    Resize(GridSize),
    /// A synchronized update just opened; re-arm the receive timeout.
    SyncArmed,
    ProcessExited(u32),
    ReaderDone,
    Close,
    /// A worker failed (panic or unrecoverable error); it will send nothing else.
    Failed(Worker, String),
    /// Test hook: make the control thread fail.
    #[cfg(test)]
    Inject(Fault),
}

/// Payload of the panics raised by `Control::Inject`.
#[cfg(test)]
pub(crate) const INJECTED_PANIC: &str = "injected control panic";

/// How `Control::Inject` makes the control thread fail.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// The control loop panics; the recovery works.
    Run,
    /// The control loop, its recovery and the hardening after the recovery all panic.
    Hardening,
    /// The control loop ends the child and returns without finishing the session.
    LostFinish,
}

/// Which worker a [`Control::Failed`] comes from.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Worker {
    Reader,
    Waiter,
}

/// State shared by the session handle and its threads.
pub(crate) struct Shared {
    pub(crate) id: SessionId,
    terminal: Mutex<Terminal>,
    /// `true` while an `Output` event is pending (set by producers, cleared by readers).
    wake_pending: AtomicBool,
    /// `true` while a `Bell` event is pending (cleared by readers, like `wake_pending`).
    bell_pending: AtomicBool,
    /// `true` while a `TitleChanged` / `TitleReset` event is pending (cleared by readers).
    title_pending: AtomicBool,
    /// Latest OSC 52 text not yet taken by the application; `ClipboardStore` is sent when it
    /// goes from empty to full.
    clipboard: Mutex<Option<String>>,
    /// OSC 9;4 progress not yet taken by the application, coalesced (the latest, and whether any
    /// reported work); `Progress` is sent when it goes from empty to full.
    progress: Mutex<Option<ProgressReport>>,
    /// OSC 9;4 state last logged (`NO_STATE` before the first), so a flood of one state logs once.
    logged_state: AtomicU8,
    state: Mutex<SessionState>,
    events: Sender<SessionEvent>,
    /// Set by `begin_close`; the control thread checks it after every message, so a close is
    /// never lost when the control queue is full.
    pub(crate) close_requested: AtomicBool,
    /// Set by the killer before it terminates the process.
    pub(crate) killed: AtomicBool,
}

impl Shared {
    pub(crate) fn new(id: SessionId, terminal: Terminal, events: Sender<SessionEvent>) -> Shared {
        Shared {
            id,
            terminal: Mutex::new(terminal),
            wake_pending: AtomicBool::new(false),
            bell_pending: AtomicBool::new(false),
            title_pending: AtomicBool::new(false),
            clipboard: Mutex::new(None),
            progress: Mutex::new(None),
            logged_state: AtomicU8::new(NO_STATE),
            state: Mutex::new(SessionState::Running),
            events,
            close_requested: AtomicBool::new(false),
            killed: AtomicBool::new(false),
        }
    }

    /// Locks the terminal, tolerating a poisoned mutex (a panicking thread must not take the
    /// whole session down with it).
    pub(crate) fn terminal(&self) -> MutexGuard<'_, Terminal> {
        self.terminal.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn state_guard(&self) -> MutexGuard<'_, SessionState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn state(&self) -> SessionState {
        self.state_guard().clone()
    }

    /// `Running` → `Closing`; returns whether the state changed.
    pub(crate) fn set_closing(&self) -> bool {
        let mut state = self.state_guard();
        if *state == SessionState::Running {
            *state = SessionState::Closing;
            tracing::debug!(session = self.id.0, "session closing");
            true
        } else {
            false
        }
    }

    /// Records the final status and emits `Exited`, only the first time it is called.
    pub(crate) fn finish(&self, status: ExitStatus) {
        {
            let mut state = self.state_guard();
            if matches!(*state, SessionState::Exited(_)) {
                return;
            }
            *state = SessionState::Exited(status.clone());
        }
        tracing::debug!(
            session = self.id.0,
            status = status.kind(),
            "session exited"
        );
        self.emit(SessionEvent::Exited(self.id, status));
    }

    /// Sends an event to the application; a gone receiver is not an error.
    fn emit(&self, event: SessionEvent) {
        let _ = self.events.send(event);
    }

    /// Forwards terminal notifications, coalesced like `Output` (§5.3): a bell or a title event
    /// only while none of its kind is pending, a clipboard or progress event only when its slot
    /// fills.
    pub(crate) fn publish(&self, events: Vec<TerminalEvent>) {
        let id = self.id;
        for event in events {
            match event {
                TerminalEvent::Bell => self.emit_once(&self.bell_pending, SessionEvent::Bell(id)),
                TerminalEvent::TitleChanged(title) => {
                    self.emit_once(&self.title_pending, SessionEvent::TitleChanged(id, title));
                }
                TerminalEvent::TitleReset => {
                    self.emit_once(&self.title_pending, SessionEvent::TitleReset(id));
                }
                TerminalEvent::ClipboardStore(text) => {
                    let was_empty = self.clipboard_slot().replace(text).is_none();
                    if was_empty {
                        self.emit(SessionEvent::ClipboardStore(id));
                    }
                }
                TerminalEvent::Progress(report) => {
                    let state = report.last.state();
                    if self.logged_state.swap(state, Ordering::AcqRel) != state {
                        tracing::debug!(session = id.0, state, "progress osc");
                    }
                    let was_empty = {
                        let mut slot = self.progress_slot();
                        let was_empty = slot.is_none();
                        // A run that ended before the application looked must still count.
                        ProgressReport::merge_into(&mut slot, report);
                        was_empty
                    };
                    if was_empty {
                        self.emit(SessionEvent::Progress(id, report.last));
                    }
                }
            }
        }
    }

    /// Emits `event` only on the `false → true` transition of `pending`.
    fn emit_once(&self, pending: &AtomicBool, event: SessionEvent) {
        if !pending.swap(true, Ordering::AcqRel) {
            self.emit(event);
        }
    }

    /// Emits `Output` only on the `false → true` transition of `wake_pending` (§5.3).
    pub(crate) fn wake(&self) {
        self.emit_once(&self.wake_pending, SessionEvent::Output(self.id));
    }

    /// The application has read the terminal: the next output, bell and title change each send
    /// a new event.
    pub(crate) fn acknowledge(&self) {
        self.wake_pending.store(false, Ordering::Release);
        self.bell_pending.store(false, Ordering::Release);
        self.title_pending.store(false, Ordering::Release);
    }

    fn clipboard_slot(&self) -> MutexGuard<'_, Option<String>> {
        self.clipboard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the latest OSC 52 text; the next copy sends a new `ClipboardStore`.
    pub(crate) fn take_clipboard(&self) -> Option<String> {
        self.clipboard_slot().take()
    }

    fn progress_slot(&self) -> MutexGuard<'_, Option<ProgressReport>> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the coalesced OSC 9;4 progress; the next one sends a new `Progress`.
    pub(crate) fn take_progress(&self) -> Option<ProgressReport> {
        self.progress_slot().take()
    }
}

/// Logs terminal responses (DSR, DA, ...) lost because the control queue was full: only the
/// session id and the length, never the bytes (§4.5). The reader calls it once per
/// backpressure episode; later drops in the same episode are not logged.
pub(crate) fn warn_responses_dropped(id: SessionId, len: usize) {
    tracing::warn!(
        session = id.0,
        len,
        "control queue full; pty responses dropped"
    );
}

/// Sends `()` when dropped, i.e. when its thread ends (normally or by unwinding).
struct DoneSignal(Sender<()>);

impl Drop for DoneSignal {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

fn spawn_named(
    name: String,
    stack: usize,
    done: Sender<()>,
    body: impl FnOnce() + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name(name)
        .stack_size(stack)
        .spawn(move || {
            let _done = DoneSignal(done);
            body();
        })
}

/// Text of a panic payload for `ExitStatus::Failed` (handed to the application, never logged).
fn panic_message(payload: &(dyn Any + Send)) -> String {
    let detail = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown payload");
    format!("panic: {detail}")
}

/// Spawns `dolf-reader-<id>`. On failure the reader is dropped with the closure.
pub(crate) fn spawn_reader(
    shared: Arc<Shared>,
    reader: PtyReader,
    control: SyncSender<Control>,
    done: Sender<()>,
) -> io::Result<JoinHandle<()>> {
    let name = format!("dolf-reader-{}", shared.id.0);
    spawn_named(name, READER_STACK, done, move || {
        // `read_loop` owns the reader, so a panic drops it while unwinding: conhost then sees a
        // broken pipe instead of blocking `ClosePseudoConsole` on a full one.
        let outcome =
            panic::catch_unwind(AssertUnwindSafe(|| read_loop(&shared, reader, &control)));
        let message = match outcome {
            Ok(()) => Control::ReaderDone,
            Err(payload) => {
                tracing::error!(session = shared.id.0, "reader thread panicked");
                Control::Failed(Worker::Reader, panic_message(payload.as_ref()))
            }
        };
        // Blocking is fine here: the reader no longer holds the pipe (at EOF, or dropped while
        // unwinding), so a full queue cannot stall `ClosePseudoConsole`. A gone control thread
        // is ignored.
        let _ = control.send(message);
    })
}

fn read_loop(shared: &Shared, mut reader: PtyReader, control: &SyncSender<Control>) {
    let id = shared.id.0;
    let mut buf = vec![0u8; READ_CHUNK];
    // Inside a backpressure episode (responses already dropped since the last successful send),
    // so the warning is logged once per episode instead of once per chunk.
    let mut dropping = false;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => {
                // ERROR_BROKEN_PIPE (109) is the normal end once the console has closed.
                tracing::debug!(session = id, code = err.raw_os_error(), "reader stopped");
                break;
            }
        };
        let (responses, events, armed) = {
            let mut terminal = shared.terminal();
            let had_deadline = terminal.sync_deadline().is_some();
            terminal.advance(&buf[..n]);
            let armed = !had_deadline && terminal.sync_deadline().is_some();
            (terminal.take_pty_responses(), terminal.take_events(), armed)
        };
        if !responses.is_empty() {
            // Never block here: the reader must keep draining or `ClosePseudoConsole` can hang.
            match control.try_send(Control::Write(responses)) {
                Ok(()) => dropping = false,
                Err(TrySendError::Disconnected(_)) => {}
                Err(TrySendError::Full(dropped)) => {
                    if !dropping {
                        let len = match &dropped {
                            Control::Write(bytes) => bytes.len(),
                            _ => 0,
                        };
                        warn_responses_dropped(shared.id, len);
                        dropping = true;
                    }
                }
            }
        }
        shared.publish(events);
        if armed {
            // If the queue is full the control thread wakes anyway and re-reads the deadline.
            let _ = control.try_send(Control::SyncArmed);
        }
        shared.wake();
    }
}

/// Spawns `dolf-waiter-<id>`.
pub(crate) fn spawn_waiter(
    shared: &Shared,
    process: Arc<ProcessHandle>,
    control: SyncSender<Control>,
    done: Sender<()>,
) -> io::Result<JoinHandle<()>> {
    let id = shared.id.0;
    spawn_named(format!("dolf-waiter-{id}"), WAITER_STACK, done, move || {
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| process.wait(None)));
        let message = match outcome {
            Ok(Ok(Some(code))) => Control::ProcessExited(code),
            Ok(Ok(None)) => Control::Failed(Worker::Waiter, "unbounded wait timed out".into()),
            Ok(Err(err)) => Control::Failed(Worker::Waiter, err.to_string()),
            Err(payload) => {
                tracing::error!(session = id, "waiter thread panicked");
                Control::Failed(Worker::Waiter, panic_message(payload.as_ref()))
            }
        };
        let _ = control.send(message);
    })
}

/// What the control thread owns.
pub(crate) struct ControlParts {
    pub(crate) shared: Arc<Shared>,
    pub(crate) rx: Receiver<Control>,
    pub(crate) pty: Pty,
    pub(crate) writer: PtyWriter,
    pub(crate) process: Arc<ProcessHandle>,
}

/// Spawns `dolf-control-<id>`. On failure the `Pty` and writer are dropped with the closure.
pub(crate) fn spawn_control(parts: ControlParts, done: Sender<()>) -> io::Result<JoinHandle<()>> {
    let name = format!("dolf-control-{}", parts.shared.id.0);
    spawn_named(name, CONTROL_STACK, done, move || {
        let mut ctl = ControlLoop::new(parts);
        let Err(payload) = panic::catch_unwind(AssertUnwindSafe(|| ctl.run())) else {
            return;
        };
        let message = panic_message(payload.as_ref());
        tracing::error!(session = ctl.shared.id.0, "control thread panicked");
        let shared = Arc::clone(&ctl.shared);
        let recovered = panic::catch_unwind(AssertUnwindSafe(|| ctl.recover(message.clone())));
        if recovered.is_err() {
            tracing::error!(session = shared.id.0, "control recovery panicked");
            // `recover` may have failed before its killer existed: close the console and end
            // the child here, so the reader and the waiter still finish.
            let hardened = panic::catch_unwind(AssertUnwindSafe(|| {
                #[cfg(test)]
                if ctl.fault == Some(Fault::Hardening) {
                    panic::panic_any(INJECTED_PANIC);
                }
                ctl.writer = None;
                ctl.pty = None;
                if let Ok(None) = ctl.process.wait(Some(Duration::ZERO)) {
                    shared.killed.store(true, Ordering::SeqCst);
                    if let Err(err) = ctl.process.terminate(1) {
                        tracing::warn!(session = shared.id.0, error = %err, "terminate failed");
                    }
                }
            }));
            if hardened.is_err() {
                tracing::error!(session = shared.id.0, "control hardening panicked");
            }
            // Whatever happened above, `Exited` is emitted (once: `finish` is first-wins).
            shared.finish(ExitStatus::Failed(message));
        }
    })
}

struct ControlLoop {
    shared: Arc<Shared>,
    /// Dropped when the session finishes, so later sends see a disconnected channel.
    rx: Option<Receiver<Control>>,
    pty: Option<Pty>,
    writer: Option<PtyWriter>,
    process: Arc<ProcessHandle>,
    exit_code: Option<u32>,
    process_gone: bool,
    reader_done: bool,
    failure: Option<String>,
    closing: bool,
    killer: Option<JoinHandle<()>>,
    /// Set by `Control::Inject`.
    #[cfg(test)]
    fault: Option<Fault>,
}

impl ControlLoop {
    fn new(parts: ControlParts) -> ControlLoop {
        ControlLoop {
            shared: parts.shared,
            rx: Some(parts.rx),
            pty: Some(parts.pty),
            writer: Some(parts.writer),
            process: parts.process,
            exit_code: None,
            process_gone: false,
            reader_done: false,
            failure: None,
            closing: false,
            killer: None,
            #[cfg(test)]
            fault: None,
        }
    }

    fn done(&self) -> bool {
        self.process_gone && self.reader_done
    }

    fn run(&mut self) {
        while !self.done() {
            if let Some(message) = self.next_message() {
                self.handle(message);
                #[cfg(test)]
                if self.fault == Some(Fault::LostFinish) {
                    let _ = self.process.terminate(1);
                    // Returning drops the console and the queue, so the workers finish too.
                    return;
                }
            } else {
                // Every sender is gone; nothing can arrive any more.
                self.failure
                    .get_or_insert_with(|| "control channel disconnected".into());
                self.begin_shutdown();
                self.process_gone = true;
                self.reader_done = true;
            }
            if self.shared.close_requested.load(Ordering::Acquire) {
                self.begin_shutdown();
            }
        }
        self.finish();
    }

    /// Blocks for the next message, waking only at a synchronized-update deadline.
    fn next_message(&mut self) -> Option<Control> {
        loop {
            let deadline = self.shared.terminal().sync_deadline();
            let rx = self.rx.as_ref()?;
            let Some(deadline) = deadline else {
                return rx.recv().ok();
            };
            let now = Instant::now();
            if deadline > now {
                match rx.recv_timeout(deadline - now) {
                    Ok(message) => return Some(message),
                    Err(RecvTimeoutError::Disconnected) => return None,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
            self.flush_sync(Instant::now());
        }
    }

    fn handle(&mut self, message: Control) {
        let id = self.shared.id.0;
        match message {
            Control::Write(bytes) => self.write(&bytes),
            Control::Resize(size) => self.resize(size),
            Control::SyncArmed => {}
            Control::ProcessExited(code) => {
                tracing::debug!(session = id, code, "process exited");
                self.exit_code = Some(code);
                self.process_gone = true;
                self.close_console();
            }
            Control::ReaderDone => {
                tracing::debug!(session = id, "reader done");
                self.reader_done = true;
            }
            Control::Close => self.begin_shutdown(),
            Control::Failed(worker, message) => {
                tracing::debug!(session = id, ?worker, "worker failed");
                self.failure.get_or_insert(message);
                // Start the close sequence before marking the worker as done, so a failed
                // waiter still gets the killer as a safety net.
                self.begin_shutdown();
                match worker {
                    Worker::Reader => self.reader_done = true,
                    Worker::Waiter => self.process_gone = true,
                }
            }
            #[cfg(test)]
            Control::Inject(fault) => {
                self.fault = Some(fault);
                if fault != Fault::LostFinish {
                    panic::panic_any(INJECTED_PANIC);
                }
            }
        }
    }

    fn write(&mut self, bytes: &[u8]) {
        let Some(writer) = self.writer.as_mut() else {
            return;
        };
        if let Err(err) = writer.write_all(bytes) {
            tracing::debug!(
                session = self.shared.id.0,
                len = bytes.len(),
                code = err.raw_os_error(),
                "input write failed; dropping writer"
            );
            self.writer = None;
        }
    }

    /// `ResizePseudoConsole` and `Terminal::resize` under the same lock (§5.1).
    fn resize(&mut self, size: GridSize) {
        let mut terminal = self.shared.terminal();
        if let (Some(pty), Ok(pty_size)) = (&self.pty, PtySize::new(size.cols, size.rows))
            && let Err(err) = pty.resize(pty_size)
        {
            tracing::debug!(session = self.shared.id.0, error = %err, "pty resize failed");
        }
        terminal.resize(size);
    }

    /// Force-closes an expired synchronized update and forwards what it produced.
    fn flush_sync(&mut self, now: Instant) {
        let (responses, events) = {
            let mut terminal = self.shared.terminal();
            if terminal.sync_deadline().is_none_or(|d| now < d) {
                return;
            }
            terminal.flush_expired_sync(now);
            (terminal.take_pty_responses(), terminal.take_events())
        };
        if !responses.is_empty() {
            self.write(&responses);
        }
        self.shared.publish(events);
        self.shared.wake();
    }

    fn close_console(&mut self) {
        if let Some(pty) = self.pty.as_mut() {
            // May block until conhost exits; the reader keeps draining meanwhile (§5.2).
            pty.close_console();
            tracing::debug!(session = self.shared.id.0, "console closed");
        }
    }

    /// The close sequence (§5.2): start the grace timer, then close the console while the
    /// reader drains. Idempotent.
    fn begin_shutdown(&mut self) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.shared.set_closing();
        if !self.process_gone && self.killer.is_none() {
            self.killer = spawn_killer(&self.shared, &self.process);
        }
        self.close_console();
    }

    fn join_killer(&mut self) {
        if let Some(killer) = self.killer.take() {
            let _ = killer.join();
        }
    }

    fn finish(&mut self) {
        // Not necessarily immediate: the killer returns once the process exits or after
        // terminating it, so this join can take up to `CLOSE_GRACE` (plus `terminate`'s own
        // wait), e.g. when a failed waiter marked the process gone while it still runs.
        self.join_killer();
        let killed = self.shared.killed.load(Ordering::SeqCst);
        let status = match (self.failure.take(), self.exit_code) {
            (Some(message), _) => ExitStatus::Failed(message),
            (None, _) if killed => ExitStatus::Killed,
            (None, Some(code)) => ExitStatus::Exited(code),
            (None, None) => ExitStatus::Failed("exit code unavailable".into()),
        };
        self.writer = None;
        self.pty = None;
        self.rx = None;
        self.shared.finish(status);
    }

    /// After a panic in [`ControlLoop::run`]: close the console (the reader keeps draining),
    /// make sure the process ends within [`CLOSE_GRACE`], wait (bounded) for the workers and
    /// finish as `Failed`.
    fn recover(&mut self, message: String) {
        #[cfg(test)]
        if self.fault == Some(Fault::Hardening) {
            panic::panic_any(INJECTED_PANIC);
        }
        self.failure.get_or_insert(message);
        self.writer = None;
        self.closing = true;
        self.shared.set_closing();
        if !self.process_gone && self.killer.is_none() {
            self.killer = spawn_killer(&self.shared, &self.process);
        }
        // Dropping the `Pty` closes the console.
        self.pty = None;
        let deadline = Instant::now() + CLOSE_GRACE;
        while !self.done() {
            let Some(rx) = self.rx.as_ref() else { break };
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Control::ProcessExited(code)) => {
                    self.exit_code = Some(code);
                    self.process_gone = true;
                }
                Ok(Control::Failed(Worker::Waiter, _)) => self.process_gone = true,
                Ok(Control::ReaderDone | Control::Failed(Worker::Reader, _)) => {
                    self.reader_done = true;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        self.finish();
    }
}

/// Spawns `dolf-killer-<id>`; if the thread cannot be created, does its job inline (still
/// bounded by [`CLOSE_GRACE`]) and returns `None`.
fn spawn_killer(shared: &Arc<Shared>, process: &Arc<ProcessHandle>) -> Option<JoinHandle<()>> {
    let (s, p) = (Arc::clone(shared), Arc::clone(process));
    let spawned = thread::Builder::new()
        .name(format!("dolf-killer-{}", shared.id.0))
        .stack_size(KILLER_STACK)
        .spawn(move || kill_after_grace(&s, &p));
    match spawned {
        Ok(handle) => Some(handle),
        Err(err) => {
            tracing::warn!(
                session = shared.id.0,
                code = err.raw_os_error(),
                "killer thread spawn failed; waiting inline"
            );
            kill_after_grace(shared, process);
            None
        }
    }
}

fn kill_after_grace(shared: &Shared, process: &ProcessHandle) {
    if let Ok(Some(_)) = process.wait(Some(CLOSE_GRACE)) {
        return;
    }
    // Flag first: once the process dies, every observer of its exit must see `killed`.
    shared.killed.store(true, Ordering::SeqCst);
    match process.terminate(1) {
        Ok(()) => tracing::debug!(session = shared.id.0, "process terminated after grace"),
        Err(err) => tracing::warn!(session = shared.id.0, error = %err, "terminate failed"),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use dolf_term::{GridSize, Progress, ProgressReport, Terminal, TerminalConfig};

    use super::Shared;
    use crate::event::{SessionEvent, SessionId};

    #[test]
    fn progress_flood_coalesces_to_one_event() {
        let (tx, rx) = mpsc::channel();
        let terminal = Terminal::new(GridSize::new(80, 24), &TerminalConfig::default());
        let shared = Shared::new(SessionId(1), terminal, tx);
        for i in 0..1000u32 {
            let osc = format!("\x1b]9;4;1;{}\x07", i % 101);
            let events = {
                let mut t = shared.terminal();
                t.advance(osc.as_bytes());
                t.take_events()
            };
            shared.publish(events);
        }
        let seen: Vec<SessionEvent> = rx.try_iter().collect();
        assert_eq!(
            seen,
            [SessionEvent::Progress(SessionId(1), Progress::Normal(0))]
        );
        // The last OSC carried 999 % 101 = 90.
        assert_eq!(
            shared.take_progress(),
            Some(ProgressReport {
                last: Progress::Normal(90),
                worked: true
            })
        );
        assert_eq!(shared.take_progress(), None);
        // Once taken, the next progress sends a new event.
        let events = {
            let mut t = shared.terminal();
            t.advance(b"\x1b]9;4;0\x07");
            t.take_events()
        };
        shared.publish(events);
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [SessionEvent::Progress(SessionId(1), Progress::Clear)]
        );
    }

    #[test]
    fn a_run_that_ends_before_it_is_taken_is_reported_as_worked() {
        let (tx, rx) = mpsc::channel();
        let terminal = Terminal::new(GridSize::new(80, 24), &TerminalConfig::default());
        let shared = Shared::new(SessionId(1), terminal, tx);
        // Two batches before the application takes the slot: Working, then the end.
        for osc in [&b"\x1b]9;4;3\x07"[..], b"\x1b]9;4;0\x07"] {
            let events = {
                let mut t = shared.terminal();
                t.advance(osc);
                t.take_events()
            };
            shared.publish(events);
        }
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [SessionEvent::Progress(
                SessionId(1),
                Progress::Indeterminate
            )]
        );
        assert_eq!(
            shared.take_progress(),
            Some(ProgressReport {
                last: Progress::Clear,
                worked: true
            })
        );
    }
}
