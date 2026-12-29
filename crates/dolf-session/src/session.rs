//! `Session`: a `Pty` joined with a `Terminal` (ARCHITECTURE.md §5.2, §5.3).

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dolf_conpty::{Pty, PtyError, PtySize, SpawnRequest};
use dolf_term::{GridSize, KeyEvent, ProgressReport, ShellReport, Terminal, encode_key};

use crate::event::{ExitStatus, SessionEvent, SessionId, SessionState};
use crate::program::{Program, SessionSpec};

#[cfg(test)]
use crate::threads::Fault;
use crate::threads::{self, Control, ControlParts, Running, Shared};

/// How long a closing child gets to exit on its own before it is terminated.
pub const CLOSE_GRACE: Duration = Duration::from_secs(3);

/// Upper bound for [`Session::close`].
pub const CLOSE_LIMIT: Duration = Duration::from_secs(5);

/// Capacity of the input queue towards the child.
pub const INPUT_QUEUE: usize = 256;

/// Size of each read from the pseudoconsole output.
pub const READ_CHUNK: usize = 65_536;

/// Part of [`CLOSE_LIMIT`] spent waiting for the threads; the rest covers the fallback.
///
/// Worst case of [`Session::close`]: `JOIN_BUDGET` (3.8 s) + `TERMINATE_MAX_WAIT` (1 s) +
/// `FALLBACK_MARGIN` (0.2 s) = 5 s = [`CLOSE_LIMIT`]. The normal path fits well inside it: the
/// killer terminates a child that outlives [`CLOSE_GRACE`] (3 s) about 0.8 s before the budget
/// runs out.
///
/// The bound of `SessionManager::close_all` (see its doc) is stated in terms of `JOIN_BUDGET`,
/// `TERMINATE_MAX_WAIT` and `FALLBACK_MARGIN`; keep it in sync when they change.
pub(crate) const JOIN_BUDGET: Duration = Duration::from_millis(3_800);

/// Longest wait inside `ProcessHandle::terminate` (on `ACCESS_DENIED` it waits up to 1 s for
/// the process to become signaled).
const TERMINATE_MAX_WAIT: Duration = Duration::from_secs(1);

/// Kept free for the fallback's own work: polling the exit code, joining the finished threads
/// and emitting `Exited`.
const FALLBACK_MARGIN: Duration = Duration::from_millis(200);

const _: () = assert!(
    JOIN_BUDGET.as_millis() + TERMINATE_MAX_WAIT.as_millis() + FALLBACK_MARGIN.as_millis()
        <= CLOSE_LIMIT.as_millis(),
    "the close fallback could overshoot CLOSE_LIMIT"
);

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
    shared: Arc<Shared>,
    running: Arc<Running>,
    control: SyncSender<Control>,
    threads: Vec<JoinHandle<()>>,
    /// One `()` per thread when it ends. In a `Mutex` only so that `Session` is `Sync`; it is
    /// read through `&mut self`, never locked.
    done: Mutex<Receiver<()>>,
    closed: bool,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("id", &self.id)
            .field("pid", &self.pid())
            .field("state", &self.state())
            .finish_non_exhaustive()
    }
}

fn session_env(
    id: SessionId,
    inherited_term: Option<&std::ffi::OsStr>,
) -> Vec<(OsString, OsString)> {
    let mut vars: Vec<_> = [
        ("TERM_PROGRAM", "DolfTerm".to_owned()),
        ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION").to_owned()),
        ("COLORTERM", "truecolor".to_owned()),
        ("DOLFTERM_SESSION", id.0.to_string()),
    ]
    .into_iter()
    .map(|(name, value)| (OsString::from(name), OsString::from(value)))
    .collect();
    // The new pseudoconsole has its own colour capabilities even when the
    // parent process had no terminal. Preserve custom profiles and NO_COLOR.
    if inherited_term.is_none_or(|v| v.is_empty() || v.eq_ignore_ascii_case("dumb")) {
        vars.push(("TERM".into(), "xterm-256color".into()));
    }
    vars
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

/// Validates `size` against the terminal limits (`1..=MAX_COLS` x `1..=MAX_ROWS`).
fn pty_size(size: GridSize) -> Result<PtySize, PtyError> {
    if size.cols > dolf_term::MAX_COLS || size.rows > dolf_term::MAX_ROWS {
        return Err(PtyError::InvalidSize);
    }
    PtySize::new(size.cols, size.rows)
}

fn send_error<T>(err: &TrySendError<T>) -> SessionError {
    match err {
        TrySendError::Full(_) => SessionError::InputBackpressure,
        TrySendError::Disconnected(_) => SessionError::Closed,
    }
}

impl Session {
    /// Launches `spec.program` in a new pseudoconsole and starts the session threads. A
    /// `spec.then` that cannot start ends the session, as if there were none.
    ///
    /// Events for this session go to `events`; [`SessionEvent::Exited`] is the last one that
    /// matters, and consumers must ignore anything that arrives for the session after it.
    ///
    /// # Errors
    /// [`SessionError::Spawn`] if the size is out of range, or the pseudoconsole, the process
    /// or a thread cannot be created (nothing is left running in that case).
    pub fn spawn(
        id: SessionId,
        spec: SessionSpec,
        events: Sender<SessionEvent>,
    ) -> Result<Session, SessionError> {
        let size = pty_size(spec.size)?;
        let request = |program: Program| SpawnRequest {
            program: program.path,
            args: program.args,
            cwd: spec.cwd.clone(),
            env: [
                session_env(id, std::env::var_os("TERM").as_deref()),
                program.env,
            ]
            .concat(),
            size,
        };
        let next = spec.then.map(request);
        let (pty, reader, writer) = Pty::spawn(&request(spec.program))?;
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
        let running = Arc::new(Running::new(pid, Arc::clone(&process)));
        let (waiter, processes) = mpsc::channel();
        let _ = waiter.send(Arc::clone(&process));
        match threads::spawn_waiter(&shared, processes, control.clone(), done_tx.clone()) {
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
            running: Arc::clone(&running),
            waiter,
            next,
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
            shared,
            running,
            control,
            threads: handles,
            done: Mutex::new(done),
            closed: false,
        })
    }

    #[must_use]
    pub fn id(&self) -> SessionId {
        self.id
    }

    /// Process id of the program that runs now (or was the last to run).
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.running.pid()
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

    /// Queues a resize of the pseudoconsole and the terminal (applied together).
    ///
    /// # Errors
    /// [`SessionError::Spawn`] with [`PtyError::InvalidSize`] for an out-of-range size; else as
    /// [`Session::write`].
    pub fn resize(&self, size: GridSize) -> Result<(), SessionError> {
        pty_size(size)?;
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

    /// Runs `f` on the terminal. Acknowledges the pending `Output`, `Bell` and title events (so
    /// the next output, bell or title change each send a new event; see [`SessionEvent`]) and
    /// first force-closes an expired synchronized update.
    ///
    /// `f` runs with the terminal locked: it must not call back into the same session
    /// ([`Session::send_key`], [`Session::with_terminal`]), which would
    /// deadlock. It should also be short, since the reader waits for the lock.
    pub fn with_terminal<R>(&self, f: impl FnOnce(&mut Terminal) -> R) -> R {
        let mut terminal = self.shared.terminal();
        self.shared.acknowledge();
        let now = Instant::now();
        if terminal.sync_deadline().is_some_and(|d| now >= d) {
            terminal.flush_expired_sync(now);
            // Forward what the flush produced, as the control thread would have.
            let responses = terminal.take_pty_responses();
            if !responses.is_empty() {
                let len = responses.len();
                if let Err(TrySendError::Full(_)) = self.control.try_send(Control::Write(responses))
                {
                    threads::warn_responses_dropped(self.id, len);
                }
            }
            self.shared.publish(terminal.take_events());
        }
        f(&mut terminal)
    }

    /// Runs `f` on the terminal as it is, without acknowledging anything: the pending `Output`,
    /// `Bell` and title events stay pending. For who reads it besides the consumer of the events
    /// (a search on a thread of its own); the rules of [`Session::with_terminal`] about the lock
    /// apply.
    pub fn read_terminal<R>(&self, f: impl FnOnce(&Terminal) -> R) -> R {
        f(&self.shared.terminal())
    }

    /// Takes the latest text an application copied with OSC 52, if any (earlier copies not taken
    /// in time are replaced). After this, the next copy sends a new
    /// [`SessionEvent::ClipboardStore`].
    #[must_use]
    pub fn take_clipboard(&self) -> Option<String> {
        self.shared.take_clipboard()
    }

    /// Takes the OSC 9;4 progress the child reported, if any: the latest value, and whether any
    /// value since the previous take reported work (so a run that started and ended in between
    /// is not lost). After this, the next progress sends a new [`SessionEvent::Progress`].
    #[must_use]
    pub fn take_progress(&self) -> Option<ProgressReport> {
        self.shared.take_progress()
    }

    /// Takes what the shell reported since the previous take, if anything: its latest folder and
    /// whether it is back at its prompt. After this, the next report sends a new
    /// [`SessionEvent::Shell`].
    #[must_use]
    pub fn take_shell(&self) -> Option<ShellReport> {
        self.shared.take_shell()
    }

    /// Test hook: makes the control thread fail (fault isolation, §9).
    #[cfg(test)]
    pub(crate) fn inject(&self, fault: Fault) {
        let _ = self.control.try_send(Control::Inject(fault));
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

    /// As [`Session::close`], but waits for the threads only until `join_deadline` (a deadline
    /// already past goes straight to the fallback). Lets several sessions share one budget.
    pub(crate) fn close_until(mut self, join_deadline: Instant) -> ExitStatus {
        self.shutdown_until(join_deadline)
    }

    fn shutdown(&mut self) -> ExitStatus {
        self.shutdown_until(Instant::now() + JOIN_BUDGET)
    }

    fn shutdown_until(&mut self, deadline: Instant) -> ExitStatus {
        self.closed = true;
        self.begin_close();
        let done = self.done.get_mut().unwrap_or_else(PoisonError::into_inner);
        let mut finished = 0;
        while finished < self.threads.len() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match done.recv_timeout(remaining) {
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
        if !matches!(self.shared.state(), SessionState::Exited(_)) {
            // Every thread ended without finishing the session (a bug, or a failure the threads
            // could not report): `Exited` must still be emitted once.
            tracing::warn!(
                session = self.id.0,
                "threads ended without finishing the session"
            );
            self.shared
                .finish(ExitStatus::Failed("session did not finish".into()));
        }
        match self.shared.state() {
            SessionState::Exited(status) => status,
            // Unreachable: `finish` above always leaves the session `Exited`.
            SessionState::Running | SessionState::Closing => {
                ExitStatus::Failed("session did not finish".into())
            }
        }
    }

    /// Status when the control thread could not finish in time: make sure the child is gone.
    fn fallback_status(&self) -> ExitStatus {
        let process = self.running.process();
        match process.wait(Some(Duration::ZERO)) {
            Ok(Some(_)) if self.shared.killed.load(Ordering::SeqCst) => ExitStatus::Killed,
            Ok(Some(code)) => ExitStatus::Exited(code),
            Ok(None) => {
                self.shared.killed.store(true, Ordering::SeqCst);
                if let Err(err) = process.terminate(1) {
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

#[cfg(test)]
mod tests;
