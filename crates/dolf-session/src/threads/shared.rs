//! What the threads of a session and its handle share.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, MutexGuard, PoisonError};

use dolf_term::{GridSize, ProgressReport, ShellReport, Terminal, TerminalEvent};

use crate::event::{ExitStatus, SessionEvent, SessionId, SessionState};

/// `Shared::logged_state` before any OSC 9;4 (valid states are 0-4).
const NO_STATE: u8 = u8::MAX;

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
    /// What the shell reported and the application has not taken yet, coalesced; `Shell` is sent
    /// when it goes from empty to full.
    shell: Mutex<Option<ShellReport>>,
    /// The last size asked for that is not applied yet; the control thread checks it after every
    /// message, like `close_requested`.
    size: Mutex<Option<GridSize>>,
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
            shell: Mutex::new(None),
            size: Mutex::new(None),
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
    /// only while none of its kind is pending, the others only when their slot fills.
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
                TerminalEvent::Shell(report) => {
                    let was_empty = {
                        let mut slot = self.shell_slot();
                        let was_empty = slot.is_none();
                        ShellReport::merge_into(&mut slot, report);
                        was_empty
                    };
                    if was_empty {
                        self.emit(SessionEvent::Shell(id));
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

    fn size_slot(&self) -> MutexGuard<'_, Option<GridSize>> {
        self.size.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Leaves `size` for the control thread, instead of any other not applied yet.
    pub(crate) fn ask_size(&self, size: GridSize) {
        *self.size_slot() = Some(size);
    }

    /// Takes the size to apply, if any.
    pub(crate) fn take_size(&self) -> Option<GridSize> {
        self.size_slot().take()
    }

    fn shell_slot(&self) -> MutexGuard<'_, Option<ShellReport>> {
        self.shell.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes what the shell reported; the next report sends a new `Shell`.
    pub(crate) fn take_shell(&self) -> Option<ShellReport> {
        self.shell_slot().take()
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
pub(super) struct DoneSignal(pub(super) Sender<()>);

impl Drop for DoneSignal {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}
