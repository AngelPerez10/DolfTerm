//! `Session`: a `Pty` joined with a `Terminal` (ARCHITECTURE.md §5.2, §5.3).

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dolf_conpty::{ProcessHandle, Pty, PtyError, PtySize, SpawnRequest};
use dolf_term::{GridSize, KeyEvent, Terminal, TerminalConfig, encode_key, encode_paste};

use crate::event::{ExitStatus, SessionEvent, SessionId, SessionState};
#[cfg(test)]
use crate::threads::Fault;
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
    /// One `()` per thread when it ends. In a `Mutex` only so that `Session` is `Sync`; it is
    /// read through `&mut self`, never locked.
    done: Mutex<Receiver<()>>,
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
    /// Launches `spec.program` in a new pseudoconsole and starts the session threads.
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
        let request = SpawnRequest {
            program: spec.program,
            args: spec.args,
            cwd: spec.cwd,
            env: session_env(id),
            size: pty_size(spec.size)?,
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
            done: Mutex::new(done),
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
    /// ([`Session::send_key`], [`Session::paste`], [`Session::with_terminal`]), which would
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

    /// Takes the latest text an application copied with OSC 52, if any (earlier copies not taken
    /// in time are replaced). After this, the next copy sends a new
    /// [`SessionEvent::ClipboardStore`].
    #[must_use]
    pub fn take_clipboard(&self) -> Option<String> {
        self.shared.take_clipboard()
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use dolf_term::{GridSize, TerminalConfig};

    use super::{CLOSE_LIMIT, Session, SessionSpec};
    use crate::event::{ExitStatus, SessionEvent, SessionId};
    use crate::threads::{Fault, INJECTED_PANIC as INJECTED};

    /// Keeps the expected panic message of the injected panic out of the test output.
    fn silence_injected_panics() {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if info.payload().downcast_ref::<&str>() != Some(&INJECTED) {
                default(info);
            }
        }));
    }

    /// An interactive `cmd.exe` that waits for input.
    fn test_spec_interactive() -> SessionSpec {
        let root = std::env::var_os("SystemRoot").expect("SystemRoot is set");
        SessionSpec {
            program: PathBuf::from(root).join(r"System32\cmd.exe"),
            args: vec!["/q".into(), "/k".into()],
            cwd: None,
            size: GridSize::new(80, 24),
            terminal: TerminalConfig::default(),
        }
    }

    /// Copy of `HOLD_SCRIPT` in `tests/common`: a PowerShell child whose console control handler
    /// never returns, so it outlives `CTRL_CLOSE_EVENT`. Prints `hold-ready` once installed.
    const HOLD_SCRIPT: &str = "Add-Type -TypeDefinition 'using System; using System.Threading; \
        using System.Runtime.InteropServices; public static class Hold { \
        public delegate bool Handler(uint t); static Handler keep = new Handler(Block); \
        static bool Block(uint t) { Thread.Sleep(Timeout.Infinite); return true; } \
        [DllImport(\"kernel32.dll\")] static extern bool SetConsoleCtrlHandler(Handler h, bool add); \
        public static void Install() { SetConsoleCtrlHandler(keep, true); } }'; \
        [Hold]::Install(); Write-Host hold-ready; Start-Sleep -Seconds 60";

    /// Windows PowerShell running [`HOLD_SCRIPT`].
    fn test_spec_hold() -> SessionSpec {
        let root = std::env::var_os("SystemRoot").expect("SystemRoot is set");
        SessionSpec {
            program: PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
            args: vec!["-NoProfile".into(), "-Command".into(), HOLD_SCRIPT.into()],
            cwd: None,
            size: GridSize::new(80, 24),
            terminal: TerminalConfig::default(),
        }
    }

    /// Returns the first event matching `pred`, skipping the others.
    fn recv_until(
        rx: &Receiver<SessionEvent>,
        pred: impl Fn(&SessionEvent) -> bool,
        timeout: Duration,
    ) -> Option<SessionEvent> {
        let deadline = Instant::now() + timeout;
        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(ev) if pred(&ev) => return Some(ev),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    /// Polls `pred` every 20 ms (acceptable only in tests) until it holds or `timeout` elapses.
    fn wait_until(pred: impl Fn() -> bool, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if pred() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_screen(s: &Session, pred: impl Fn(&str) -> bool, timeout: Duration) -> bool {
        wait_until(|| pred(&s.with_terminal(|t| t.screen_text())), timeout)
    }

    /// `close_until` honours the caller's join deadline: with one already past it does not wait
    /// for the threads (nor for the child, which ignores `CTRL_CLOSE_EVENT` and would otherwise
    /// only die after `CLOSE_GRACE`), goes straight to the fallback and kills the child.
    #[test]
    fn close_until_a_past_deadline_skips_the_join_wait() {
        let (tx, _rx) = mpsc::channel();
        let s = Session::spawn(SessionId(3), test_spec_hold(), tx).unwrap();
        assert!(wait_screen(
            &s,
            |t| t.contains("hold-ready"),
            Duration::from_secs(30)
        ));
        let process = Arc::clone(&s.process);
        let t = Instant::now();
        let status = s.close_until(Instant::now());
        let elapsed = t.elapsed();
        assert!(
            elapsed < Duration::from_millis(1_500),
            "close took {elapsed:?}"
        );
        assert_eq!(status, ExitStatus::Killed);
        assert!(matches!(
            process.wait(Some(Duration::from_secs(1))),
            Ok(Some(_))
        ));
    }

    #[test]
    fn control_thread_panic_fails_only_that_session() {
        silence_injected_panics();
        let (tx, rx) = mpsc::channel();
        let bad = Session::spawn(SessionId(1), test_spec_interactive(), tx.clone()).unwrap();
        let good = Session::spawn(SessionId(2), test_spec_interactive(), tx).unwrap();
        bad.inject(Fault::Run);
        let ev = recv_until(
            &rx,
            |e| matches!(e, SessionEvent::Exited(SessionId(1), _)),
            Duration::from_secs(10),
        )
        .unwrap();
        assert!(
            matches!(&ev, SessionEvent::Exited(_, ExitStatus::Failed(m)) if m.contains(INJECTED)),
            "unexpected {ev:?}"
        );
        // Recovery closed the console and ended the child, so every thread of `bad` stops.
        assert!(wait_until(
            || bad.threads.iter().all(JoinHandle::is_finished),
            Duration::from_secs(10)
        ));
        assert!(matches!(
            bad.process.wait(Some(Duration::ZERO)),
            Ok(Some(_))
        ));
        good.write(b"set /a 40+2\r".to_vec()).unwrap();
        assert!(wait_screen(
            &good,
            |t| t.contains("42"),
            Duration::from_secs(10)
        ));
        drop(bad);
        good.close();
    }

    /// Exited events of session `id` among `events`.
    fn exits(events: &[SessionEvent], id: SessionId) -> Vec<ExitStatus> {
        events
            .iter()
            .filter_map(|e| match e {
                SessionEvent::Exited(sid, status) if *sid == id => Some(status.clone()),
                _ => None,
            })
            .collect()
    }

    /// Even when the recovery after a control panic and the hardening after it both panic, the
    /// session finishes on its own (`Exited` exactly once) and closes within the limit.
    #[test]
    fn failed_recovery_still_emits_exited_once() {
        silence_injected_panics();
        let (tx, rx) = mpsc::channel();
        let s = Session::spawn(SessionId(4), test_spec_interactive(), tx).unwrap();
        s.inject(Fault::Hardening);
        let ev = recv_until(
            &rx,
            |e| matches!(e, SessionEvent::Exited(SessionId(4), _)),
            Duration::from_secs(10),
        );
        assert!(
            matches!(&ev, Some(SessionEvent::Exited(_, ExitStatus::Failed(m))) if m.contains(INJECTED)),
            "unexpected {ev:?}"
        );
        let t = Instant::now();
        assert!(matches!(s.close(), ExitStatus::Failed(_)));
        assert!(t.elapsed() <= CLOSE_LIMIT, "close took {:?}", t.elapsed());
        assert_eq!(exits(&rx.try_iter().collect::<Vec<_>>(), SessionId(4)), []);
    }

    /// If every thread ends without the session being finished, `close` still emits `Exited`
    /// exactly once, with the status it returns.
    #[test]
    fn close_emits_exited_when_the_threads_ended_without_finishing() {
        let (tx, rx) = mpsc::channel();
        let s = Session::spawn(SessionId(5), test_spec_interactive(), tx).unwrap();
        s.inject(Fault::LostFinish);
        assert!(wait_until(
            || s.threads.iter().all(JoinHandle::is_finished),
            Duration::from_secs(10)
        ));
        let status = s.close();
        assert!(matches!(status, ExitStatus::Failed(_)), "{status:?}");
        assert_eq!(
            exits(&rx.try_iter().collect::<Vec<_>>(), SessionId(5)),
            [status]
        );
    }
}
