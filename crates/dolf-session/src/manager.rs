//! `SessionManager`: the set of open sessions (ARCHITECTURE.md §5.2, §9).
//!
//! Each session has its own threads and state, so a failing session (even a panicking thread)
//! ends as `ExitStatus::Failed` without touching the others.

use std::collections::BTreeMap;
use std::sync::mpsc::Sender;
use std::time::Instant;

use crate::event::{ExitStatus, SessionEvent, SessionId, SessionState};
use crate::program::SessionSpec;
use crate::session::{JOIN_BUDGET, Session, SessionError};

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
        let (id, events) = self.reserve();
        let session = Session::spawn(id, spec, events)?;
        self.sessions.insert(id, session);
        Ok(id)
    }

    /// Reserves the id of a session that the caller spawns itself, with
    /// `Session::spawn(id, spec, events)`, and then hands over with [`SessionManager::insert`].
    /// This lets a manager shared behind a lock stay unlocked while the spawn runs
    /// (`CreatePseudoConsole` and `CreateProcessW` take an unbounded time). The id is consumed
    /// whether or not the spawn succeeds, as in [`SessionManager::spawn`].
    pub fn reserve(&mut self) -> (SessionId, Sender<SessionEvent>) {
        let id = SessionId(self.next_id);
        self.next_id += 1;
        (id, self.events.clone())
    }

    /// Takes over `session` (spawned with an id from [`SessionManager::reserve`]). If its id
    /// was never reserved (0, or not handed out yet) or is already held, the session is handed
    /// back unchanged, so ids stay unique and [`SessionManager::spawn`] never meets a taken one.
    ///
    /// # Errors
    /// The session itself, when its id was never reserved or is already held.
    pub fn insert(&mut self, session: Session) -> Result<SessionId, Box<Session>> {
        let id = session.id();
        if id.0 == 0 || id.0 >= self.next_id || self.sessions.contains_key(&id) {
            return Err(Box::new(session));
        }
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

    /// Removes a session without closing it, so the caller can close it elsewhere (for example
    /// on a thread of its own, since [`Session::close`] blocks up to [`crate::CLOSE_LIMIT`]);
    /// `None` if `id` is not held. Dropping the returned session closes it.
    pub fn take(&mut self, id: SessionId) -> Option<Session> {
        self.sessions.remove(&id)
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

    /// Closes every session in parallel: all close sequences start before any is joined, and
    /// all joins share one deadline, `JOIN_BUDGET` from now. The final statuses arrive as
    /// [`SessionEvent::Exited`].
    ///
    /// Bound: `JOIN_BUDGET` plus, for each session whose threads are still running at the
    /// deadline, its fallback (terminating the child: up to `TERMINATE_MAX_WAIT` +
    /// `FALLBACK_MARGIN` each). These constants live in `session.rs`. Sessions that close
    /// normally all finish inside the shared deadline, so the usual total is about one close
    /// ([`crate::CLOSE_LIMIT`] at most).
    pub fn close_all(&mut self) {
        for session in self.sessions.values() {
            session.begin_close();
        }
        let deadline = Instant::now() + JOIN_BUDGET;
        while let Some((_, session)) = self.sessions.pop_first() {
            let _ = session.close_until(deadline);
        }
    }
}

/// Dropping the manager closes its sessions as [`SessionManager::close_all`] does (in
/// parallel), not one after another.
impl Drop for SessionManager {
    fn drop(&mut self) {
        self.close_all();
    }
}
