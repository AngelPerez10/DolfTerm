//! The control thread: input, resize, synchronized updates and the close sequence.

use std::io::{self, Write};
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dolf_conpty::{ProcessHandle, Pty, PtySize, PtyWriter, SpawnRequest};
use dolf_term::GridSize;

use super::killer::spawn_killer;
use super::running::Running;
use super::shared::Shared;
use super::successor::Successor;
use super::{Control, Worker, panic_message, spawn_named};

#[cfg(test)]
use super::{Fault, INJECTED_PANIC};
use crate::event::ExitStatus;
use crate::session::CLOSE_GRACE;

const CONTROL_STACK: usize = 128 * 1024;

/// What the control thread owns.
pub(crate) struct ControlParts {
    pub(crate) shared: Arc<Shared>,
    pub(crate) rx: Receiver<Control>,
    pub(crate) pty: Pty,
    pub(crate) writer: PtyWriter,
    pub(crate) running: Arc<Running>,
    /// Where the waiter gets the processes to wait for; the first one is already there.
    pub(crate) waiter: Sender<Arc<ProcessHandle>>,
    /// What takes over when the first program ends.
    pub(crate) next: Option<SpawnRequest>,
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
                let process = ctl.running.process();
                if let Ok(None) = process.wait(Some(Duration::ZERO)) {
                    shared.killed.store(true, Ordering::SeqCst);
                    if let Err(err) = process.terminate(1) {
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
    running: Arc<Running>,
    /// Dropped with the last process, which lets the waiter end.
    waiter: Option<Sender<Arc<ProcessHandle>>>,
    next: Option<Successor>,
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
            running: parts.running,
            waiter: Some(parts.waiter),
            next: parts.next.map(Successor::new),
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
                    let _ = self.running.process().terminate(1);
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
            if let Some(size) = self.shared.take_size() {
                self.resize(size);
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
            // `run` applies the size after every message.
            Control::SyncArmed | Control::SizeAsked => {}
            Control::ProcessExited(code) => {
                tracing::debug!(session = id, code, "process exited");
                if self.start_next(code) {
                    return;
                }
                self.exit_code = Some(code);
                self.process_gone = true;
                self.waiter = None;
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

    /// Gives the console to the next program, now that one ended with `code`, if there is one,
    /// the session is not closing, the console is alive and it starts.
    fn start_next(&mut self, code: u32) -> bool {
        let closing = self.closing || self.shared.close_requested.load(Ordering::Acquire);
        let due = self.next.as_ref().is_some_and(|next| next.is_due(code));
        if closing || self.reader_done || !due {
            return false;
        }
        let events = {
            let mut terminal = self.shared.terminal();
            terminal.change_program();
            terminal.take_events()
        };
        self.shared.publish(events);
        self.shared.wake();
        let (Some(next), Some(pty), Some(waiter)) = (&mut self.next, &mut self.pty, &self.waiter)
        else {
            return false;
        };
        next.started();
        let mut started = pty.relaunch(&next.request);
        if started.is_err() && next.go_home() {
            started = pty.relaunch(&next.request);
        }
        let started = started.and_then(|()| pty.process());
        let process = match started {
            Ok(process) => Arc::new(process),
            Err(err) => {
                tracing::warn!(session = self.shared.id.0, error = %err, "next program not started");
                return false;
            }
        };
        tracing::debug!(
            session = self.shared.id.0,
            pid = pty.pid(),
            "next program running"
        );
        self.running.set(pty.pid(), Arc::clone(&process));
        waiter.send(process).is_ok()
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
            self.killer = spawn_killer(&self.shared, &self.running.process());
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
        self.waiter = None;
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
            self.killer = spawn_killer(&self.shared, &self.running.process());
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
