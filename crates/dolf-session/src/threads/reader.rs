//! The reader and the waiter.

use std::io::{self, ErrorKind, Read};
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, SyncSender, TrySendError};
use std::thread::JoinHandle;

use dolf_conpty::{ProcessHandle, PtyReader};

use super::shared::{Shared, warn_responses_dropped};
use super::{Control, Worker, panic_message, spawn_named};
use crate::session::READ_CHUNK;

const READER_STACK: usize = 256 * 1024;
const WAITER_STACK: usize = 64 * 1024;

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

/// Spawns `dolf-waiter-<id>`, which waits for one process of `processes` after another and ends
/// when the control thread will send no more.
pub(crate) fn spawn_waiter(
    shared: &Shared,
    processes: Receiver<Arc<ProcessHandle>>,
    control: SyncSender<Control>,
    done: Sender<()>,
) -> io::Result<JoinHandle<()>> {
    let id = shared.id.0;
    spawn_named(format!("dolf-waiter-{id}"), WAITER_STACK, done, move || {
        while let Ok(process) = processes.recv() {
            let outcome = panic::catch_unwind(AssertUnwindSafe(|| process.wait(None)));
            let failure = match outcome {
                Ok(Ok(Some(code))) => {
                    let _ = control.send(Control::ProcessExited(code));
                    continue;
                }
                Ok(Ok(None)) => "unbounded wait timed out".into(),
                Ok(Err(err)) => err.to_string(),
                Err(payload) => {
                    tracing::error!(session = id, "waiter thread panicked");
                    panic_message(payload.as_ref())
                }
            };
            let _ = control.send(Control::Failed(Worker::Waiter, failure));
            return;
        }
    })
}
