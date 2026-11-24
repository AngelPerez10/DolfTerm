//! `SessionManager`: the set of open sessions (ARCHITECTURE.md §5.2, §9).
//!
//! Each session has its own threads and state, so a failing session (even a panicking thread)
//! ends as `ExitStatus::Failed` without touching the others.

use std::collections::BTreeMap;
use std::sync::mpsc::Sender;

use crate::event::{ExitStatus, SessionEvent, SessionId, SessionState};
use crate::session::{Session, SessionError, SessionSpec};

/// Owns the open sessions and assigns their ids: from 1, monotonic, never reused.
#[derive(Debug)]
pub struct SessionManager {
    events: Sender<SessionEvent>,
    sessions: BTreeMap<SessionId, Session>,
    /// The id the next spawn gets.
    next_id: u64,
}

impl SessionManager {
    /// Every session sends its events to `events`.
    #[must_use]
    pub fn new(events: Sender<SessionEvent>) -> Self {
        SessionManager {
            events,
            sessions: BTreeMap::new(),
            next_id: 1,
        }
    }

    /// Starts a session and returns its id.
    ///
    /// The id is consumed even if the spawn fails (a half-started session may already have sent
    /// events with it), so ids are never reused.
    ///
    /// # Errors
    /// As [`Session::spawn`].
    pub fn spawn(&mut self, spec: SessionSpec) -> Result<SessionId, SessionError> {
        let id = SessionId(self.next_id);
        self.next_id += 1;
        let session = Session::spawn(id, spec, self.events.clone())?;
        self.sessions.insert(id, session);
        Ok(id)
    }

    #[must_use]
    pub fn get(&self, id: SessionId) -> Option<&Session> {
        self.sessions.get(&id)
    }

    /// Ids of the sessions held, ascending.
    #[must_use]
    pub fn ids(&self) -> Vec<SessionId> {
        self.sessions.keys().copied().collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    /// Closes and removes a session (within [`crate::CLOSE_LIMIT`]); `None` if `id` is not held.
    pub fn close(&mut self, id: SessionId) -> Option<ExitStatus> {
        self.sessions.remove(&id).map(Session::close)
    }

    /// Removes a session that has already exited and returns its status. A session that is still
    /// running or closing is left untouched and `None` is returned.
    pub fn reap(&mut self, id: SessionId) -> Option<ExitStatus> {
        let session = self.sessions.get(&id)?;
        if !matches!(session.state(), SessionState::Exited(_)) {
            return None;
        }
        self.sessions.remove(&id).map(Session::close)
    }

    /// Closes every session in parallel: all close sequences start before any is joined, so
    /// the total is about one close, not one per session.
    pub fn close_all(&mut self) {
        for session in self.sessions.values() {
            session.begin_close();
        }
        while let Some((_, session)) = self.sessions.pop_first() {
            let _ = session.close();
        }
    }
}
