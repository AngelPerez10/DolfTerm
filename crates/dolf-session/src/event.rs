//! Session identity, lifecycle states and the events a session sends to the application.

use dolf_term::TerminalEvent;

/// Application-assigned identifier of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);

/// How a session ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitStatus {
    /// The process exited on its own (or after the console closed) with this code.
    Exited(u32),
    /// `DolfTerm` had to terminate the process after the close grace period.
    Killed,
    /// Internal error or panic in a session thread.
    Failed(String),
}

/// Notifications from a session to the application.
///
/// [`SessionEvent::Exited`] is final: a consumer must ignore any event for a session that
/// arrives after its `Exited` (another thread of the session may still be draining its last
/// events).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// New output is available; sent at most once until the terminal is read again.
    Output(SessionId),
    TitleChanged(SessionId, String),
    TitleReset(SessionId),
    Bell(SessionId),
    ClipboardStore(SessionId, String),
    /// The session finished; sent exactly once.
    Exited(SessionId, ExitStatus),
}

/// Lifecycle of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    Running,
    Closing,
    Exited(ExitStatus),
}

impl ExitStatus {
    /// Content-free name of the variant, for logs.
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            ExitStatus::Exited(_) => "exited",
            ExitStatus::Killed => "killed",
            ExitStatus::Failed(_) => "failed",
        }
    }
}

/// Tags a terminal notification with its session.
pub(crate) fn session_event(id: SessionId, event: TerminalEvent) -> SessionEvent {
    match event {
        TerminalEvent::TitleChanged(title) => SessionEvent::TitleChanged(id, title),
        TerminalEvent::TitleReset => SessionEvent::TitleReset(id),
        TerminalEvent::Bell => SessionEvent::Bell(id),
        TerminalEvent::ClipboardStore(text) => SessionEvent::ClipboardStore(id, text),
    }
}
