//! `Session`: a `Pty` joined with a `Terminal` (ARCHITECTURE.md §5.2, §5.3).

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dolf_conpty::{ProcessHandle, Pty, PtyError, PtySize, SpawnRequest};
use dolf_term::{GridSize, KeyEvent, Terminal, TerminalConfig, encode_key, encode_paste};

use crate::event::{ExitStatus, SessionEvent, SessionId, SessionState};
use crate::threads::{self, Control, ControlParts, Shared};

/// How long a closing child gets to exit on its own before it is terminated.
pub const CLOSE_GRACE: Duration = Duration::from_secs(3);
/// Upper bound for [`Session::close`].
pub const CLOSE_LIMIT: Duration = Duration::from_secs(5);
/// Capacity of the input queue towards the child.
pub const INPUT_QUEUE: usize = 256;
/// Size of each read from the pseudoconsole output.
pub const READ_CHUNK: usize = 65_536;

/// Part of [`CLOSE_LIMIT`] spent waiting for the threads; the rest covers the fallback.
const JOIN_BUDGET: Duration = Duration::from_millis(4_500);

/// What to run in a session.
#[derive(Debug, Clone)]
pub struct SessionSpec {
    /// Absolute path of the executable.
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Working directory; `None` inherits `DolfTerm`'s.
    pub cwd: Option<PathBuf>,
    pub size: GridSize,
    pub terminal: TerminalConfig,
}

/// Errors of [`Session`] operations.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The pseudoconsole, the process or a session thread could not be created, or a size is
    /// out of range.
    #[error(transparent)]
    Spawn(#[from] PtyError),
    /// The input queue is full because the child is not consuming input.
    #[error("input queue full")]
    InputBackpressure,
    /// The session has finished.
    #[error("session closed")]
    Closed,
}

/// A running terminal session: a child process in a pseudoconsole, its terminal state and the
/// reader, control and waiter threads that connect them.
pub struct Session {
    id: SessionId,
    pid: u32,
    shared: Arc<Shared>,
    control: SyncSender<Control>,
    process: Arc<ProcessHandle>,
    threads: Vec<JoinHandle<()>>,
    /// One `()` per thread when it ends.
    done: Receiver<()>,
    closed: bool,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("id", &self.id)
            .field("pid", &self.pid)
            .field("state", &self.state())
            .finish_non_exhaustive()
    }
}

fn session_env(id: SessionId) -> Vec<(OsString, OsString)> {
    [
        ("TERM_PROGRAM", "DolfTerm".to_owned()),
        ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION").to_owned()),
        ("COLORTERM", "truecolor".to_owned()),
        ("DOLFTERM_SESSION", id.0.to_string()),
    ]
    .into_iter()
    .map(|(name, value)| (OsString::from(name), OsString::from(value)))
    .collect()
}

fn thread_error(err: &io::Error) -> SessionError {
    SessionError::Spawn(PtyError::Win32 {
        call: "CreateThread",
        code: err.raw_os_error().map_or(0, i32::cast_unsigned),
    })
}

fn join_all(handles: Vec<JoinHandle<()>>) {
    for handle in handles {
        let _ = handle.join();
    }
}

fn send_error<T>(err: &TrySendError<T>) -> SessionError {
    match err {
        TrySendError::Full(_) => SessionError::InputBackpressure,
        TrySendError::Disconnected(_) => SessionError::Closed,
    }
}

impl Session {
    /// Launches `spec.program` in a new pseudoconsole and starts the session threads.
    ///
    /// # Errors
    /// [`SessionError::Spawn`] if the size is out of range, or the pseudoconsole, the process
    /// or a thread cannot be created (nothing is left running in that case).
    pub fn spawn(
        id: SessionId,
        spec: SessionSpec,
        events: Sender<SessionEvent>,
    ) -> Result<Session, SessionError> {
        let request = SpawnRequest {
            program: spec.program,
            args: spec.args,
            cwd: spec.cwd,
            env: session_env(id),
            size: PtySize::new(spec.size.cols, spec.size.rows)?,
        };
        let (pty, reader, writer) = Pty::spawn(&request)?;
        let pid = pty.pid();
        let process = match pty.process() {
            Ok(process) => Arc::new(process),
            Err(err) => {
                // Drop the reader first: with nobody draining, closing the console could block.
                drop(reader);
                drop(writer);
                drop(pty);
                return Err(err.into());
            }
        };
        let shared = Arc::new(Shared::new(
            id,
            Terminal::new(spec.size, &spec.terminal),
            events,
        ));
        let (control, rx) = mpsc::sync_channel(INPUT_QUEUE);
        let (done_tx, done) = mpsc::channel();
        let mut handles = Vec::with_capacity(3);

        // Reader first, so the output is drained from the start and on every error path.
        match threads::spawn_reader(
            Arc::clone(&shared),
            reader,
            control.clone(),
            done_tx.clone(),
        ) {
            Ok(handle) => handles.push(handle),
            Err(err) => {
                let _ = process.terminate(1);
                drop(writer);
                drop(pty);
                return Err(thread_error(&err));
            }
        }
        match threads::spawn_waiter(
            &shared,
            Arc::clone(&process),
            control.clone(),
            done_tx.clone(),
        ) {
            Ok(handle) => handles.push(handle),
            Err(err) => {
                let _ = process.terminate(1);
                drop(writer);
                drop(pty);
                join_all(handles);
                return Err(thread_error(&err));
            }
        }
        let parts = ControlParts {
            shared: Arc::clone(&shared),
            rx,
            pty,
            writer,
            process: Arc::clone(&process),
        };
        match threads::spawn_control(parts, done_tx) {
            Ok(handle) => handles.push(handle),
            Err(err) => {
                // The failed spawn dropped the `Pty` (closing the console) and the writer.
                let _ = process.terminate(1);
                join_all(handles);
                return Err(thread_error(&err));
            }
        }
        tracing::debug!(session = id.0, pid, "session running");
        Ok(Session {
            id,
            pid,
            shared,
            control,
            process,
            threads: handles,
            done,
            closed: false,
        })
    }

    #[must_use]
    pub fn id(&self) -> SessionId {
        self.id
    }

    /// Process id of the child.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Queues bytes for the child without blocking.
    ///
    /// # Errors
    /// [`SessionError::InputBackpressure`] if the input queue is full,
    /// [`SessionError::Closed`] if the session has finished.
    pub fn write(&self, bytes: Vec<u8>) -> Result<(), SessionError> {
        self.send(Control::Write(bytes))
    }

    /// Encodes a key with the terminal's current input modes and queues it; keys without an
    /// encoding are ignored.
    ///
    /// # Errors
    /// As [`Session::write`].
    pub fn send_key(&self, ev: &KeyEvent) -> Result<(), SessionError> {
        let modes = self.shared.terminal().input_modes();
        match encode_key(ev, modes) {
            Some(bytes) => self.write(bytes),
            None => Ok(()),
        }
    }

    /// Sanitizes and encodes pasted text (bracketed if the application asked) and queues it.
    ///
    /// # Errors
    /// As [`Session::write`].
    pub fn paste(&self, text: &str) -> Result<(), SessionError> {
        let modes = self.shared.terminal().input_modes();
        let bytes = encode_paste(text, modes);
        if bytes.is_empty() {
            return Ok(());
        }
        self.write(bytes)
    }

    /// Queues a resize of the pseudoconsole and the terminal (applied together).
    ///
    /// # Errors
    /// [`SessionError::Spawn`] with [`PtyError::InvalidSize`] for an out-of-range size; else as
    /// [`Session::write`].
    pub fn resize(&self, size: GridSize) -> Result<(), SessionError> {
        PtySize::new(size.cols, size.rows)?;
        self.send(Control::Resize(size))
    }

    fn send(&self, message: Control) -> Result<(), SessionError> {
        if matches!(self.shared.state(), SessionState::Exited(_)) {
            return Err(SessionError::Closed);
        }
        self.control
            .try_send(message)
            .map_err(|err| send_error(&err))
    }

    /// Runs `f` on the terminal. Clears the pending-output flag (so the next output sends a new
    /// `Output` event) and first force-closes an expired synchronized update.
    pub fn with_terminal<R>(&self, f: impl FnOnce(&mut Terminal) -> R) -> R {
        let mut terminal = self.shared.terminal();
        self.shared.wake_pending.store(false, Ordering::Release);
        let now = Instant::now();
        if terminal.sync_deadline().is_some_and(|d| now >= d) {
            terminal.flush_expired_sync(now);
            // Forward what the flush produced, as the control thread would have.
            let responses = terminal.take_pty_responses();
            if !responses.is_empty() {
                let _ = self.control.try_send(Control::Write(responses));
            }
            self.shared.publish(terminal.take_events());
        }
        f(&mut terminal)
    }

    #[must_use]
    pub fn state(&self) -> SessionState {
        self.shared.state()
    }

    /// Starts the close sequence without blocking. Idempotent.
    pub fn begin_close(&self) {
        self.shared.set_closing();
        if !self.shared.close_requested.swap(true, Ordering::AcqRel) {
            // If the queue is full, the control thread sees `close_requested` after its next
            // message; if it is gone, the session has already finished.
            let _ = self.control.try_send(Control::Close);
        }
    }

    /// Closes the session and joins its threads; returns within [`CLOSE_LIMIT`].
    #[allow(clippy::must_use_candidate)] // closing only for its effect is fine
    pub fn close(mut self) -> ExitStatus {
        self.shutdown()
    }

    fn shutdown(&mut self) -> ExitStatus {
        self.closed = true;
        let deadline = Instant::now() + JOIN_BUDGET;
        self.begin_close();
        let mut finished = 0;
        while finished < self.threads.len() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match self.done.recv_timeout(remaining) {
                Ok(()) => finished += 1,
                Err(_) => break,
            }
        }
        let pending = self.threads.len() - finished;
        for handle in self.threads.drain(..) {
            // Every finished thread has signalled; a pending one is left detached rather than
            // breaking the close bound.
            if pending == 0 || handle.is_finished() {
                let _ = handle.join();
            }
        }
        if pending > 0 {
            tracing::warn!(
                session = self.id.0,
                pending,
                "session threads did not stop in time; detached"
            );
            self.shared.finish(self.fallback_status());
        }
        match self.shared.state() {
            SessionState::Exited(status) => status,
            SessionState::Running | SessionState::Closing => {
                ExitStatus::Failed("session did not finish".into())
            }
        }
    }

    /// Status when the control thread could not finish in time: make sure the child is gone.
    fn fallback_status(&self) -> ExitStatus {
        match self.process.wait(Some(Duration::ZERO)) {
            Ok(Some(_)) if self.shared.killed.load(Ordering::SeqCst) => ExitStatus::Killed,
            Ok(Some(code)) => ExitStatus::Exited(code),
            Ok(None) => {
                self.shared.killed.store(true, Ordering::SeqCst);
                if let Err(err) = self.process.terminate(1) {
                    tracing::warn!(session = self.id.0, error = %err, "terminate failed");
                }
                ExitStatus::Killed
            }
            Err(err) => ExitStatus::Failed(err.to_string()),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.shutdown();
        }
    }
}
