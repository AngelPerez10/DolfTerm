//! Joins a `Pty` and a `Terminal`: per-session I/O threads, coalesced events, lifecycle and the multi-session `SessionManager`.
#![forbid(unsafe_code)]

mod event;
mod manager;
mod session;
mod threads;

pub use event::{ExitStatus, SessionEvent, SessionId, SessionState};
pub use manager::SessionManager;
pub use session::{
    CLOSE_GRACE, CLOSE_LIMIT, INPUT_QUEUE, Program, READ_CHUNK, Session, SessionError, SessionSpec,
};
