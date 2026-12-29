//! Joins a `Pty` and a `Terminal`: per-session I/O threads, coalesced events, lifecycle and the multi-session `SessionManager`.
#![forbid(unsafe_code)]

mod environment;
mod event;
mod manager;
mod program;
mod session;
mod threads;

pub use event::{ExitStatus, SessionEvent, SessionId, SessionState};
pub use manager::SessionManager;
pub use program::{Program, SessionSpec};
pub use session::{CLOSE_GRACE, CLOSE_LIMIT, INPUT_QUEUE, READ_CHUNK, Session, SessionError};
