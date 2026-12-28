//! Session identity, lifecycle states and the events a session sends to the application.

use dolf_term::Progress;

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
/// Every kind except `Exited` is coalesced (§5.3), so a flood from the child leaves at most one
/// pending event of each kind per session: a new one is sent only after the application has
/// acknowledged the previous one, by reading the terminal with
/// [`Session::with_terminal`](crate::Session::with_terminal) (`Output`, `Bell`, title events)
/// or by taking the text with [`Session::take_clipboard`](crate::Session::take_clipboard)
/// (`ClipboardStore`) or the value with [`Session::take_progress`](crate::Session::take_progress)
/// (`Progress`), or what the shell reported with
/// [`Session::take_shell`](crate::Session::take_shell) (`Shell`).
///
/// [`SessionEvent::Exited`] is final: a consumer must ignore any event for a session that
/// arrives after its `Exited` (another thread of the session may still be draining its last
/// events).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// New output is available. Not sent again until `with_terminal` is called.
    Output(SessionId),
    /// The title changed; it carries the title at send time. Title events (this and
    /// `TitleReset`) are not sent again until `with_terminal` is called, so later changes are
    /// read from there: `with_terminal(|t| t.title())` always gives the current title.
    TitleChanged(SessionId, String),
    /// The title was reset to none; coalesced together with `TitleChanged`.
    TitleReset(SessionId),
    /// The child rang the bell, once or more. Not sent again until `with_terminal` is called.
    Bell(SessionId),
    /// The child copied text with OSC 52 (only with `ClipboardPolicy::CopyOnly`); the text is
    /// taken with `take_clipboard`, which always returns the latest copy. Not sent again until
    /// `take_clipboard` has emptied the slot.
    ClipboardStore(SessionId),
    /// The child reported OSC 9;4 progress; it carries the value at send time. The latest value
    /// is taken with `take_progress`; not sent again until `take_progress` has emptied the slot.
    Progress(SessionId, Progress),
    /// The shell reported its folder or that it is back at its prompt; taken with `take_shell`,
    /// and not sent again until then.
    Shell(SessionId),
    /// The session finished; sent exactly once, never coalesced.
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
