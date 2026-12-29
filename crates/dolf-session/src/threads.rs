//! The per-session threads (ARCHITECTURE.md §4.3, §5.2, §5.3).
//!
//! - `dolf-reader-<id>` drains the pseudoconsole output into the terminal. It never blocks on
//!   anything but the pipe until EOF, so `ClosePseudoConsole` can always complete.
//! - `dolf-waiter-<id>` waits for the child process to exit, and then for the one that took over.
//! - `dolf-control-<id>` owns the `Pty` and the `PtyWriter`: input, resize, synchronized-update
//!   deadlines, the program that takes over and the close sequence. It is the only thread that
//!   finishes the session.
//! - `dolf-killer-<id>` is spawned by the control thread on close: it terminates the process if
//!   it is still alive after [`CLOSE_GRACE`].
//!
//! Logs carry only session ids, lengths, states and error codes (§4.5).

mod control;
mod killer;
mod reader;
mod running;
mod shared;
mod successor;

use std::any::Any;
use std::io;
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};

pub(crate) use control::{ControlParts, spawn_control};
pub(crate) use reader::{spawn_reader, spawn_waiter};
pub(crate) use running::Running;
use shared::DoneSignal;
pub(crate) use shared::{Shared, warn_responses_dropped};

/// Messages to the control thread.
pub(crate) enum Control {
    /// Bytes for the child: user input or terminal responses.
    Write(Vec<u8>),
    /// There is a size to apply (`Shared::ask_size`).
    SizeAsked,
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

#[cfg(test)]
mod tests;
