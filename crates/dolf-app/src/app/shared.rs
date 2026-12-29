//! What the worker threads leave for the UI thread.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

use dolf_session::{Session, SessionEvent, SessionId, SessionManager};
use dolf_ui::PaneId;

use super::agents::{Activity, AgentTrack};
use super::procs::ProcWorker;
use super::startup::StartError;
use super::tabs::{Launched, Pane};
use super::views::BranchRead;
use super::{procs, project, search, usage};
use crate::agent_cli::FoundAgents;

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// State shared by the UI thread, the background threads and `main`.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    /// The sessions of every tab (one manager, created before the first tab starts); the
    /// window's closer thread takes it to close them all.
    pub(super) sessions: Mutex<Option<SessionManager>>,
    /// What each starter thread delivered for its pane, in arrival order.
    pub(super) started: Mutex<VecDeque<(PaneId, Result<Launched, StartError>)>>,
    /// Session events waiting for the UI thread.
    pub(super) events: Mutex<VecDeque<SessionEvent>>,
    /// The agents found on `PATH`, once the `dolf-agents` thread looked.
    pub(super) agents: Mutex<Option<FoundAgents>>,
    /// Branches read by the `dolf-git` threads for New session tabs, in arrival order.
    pub(super) branches: Mutex<VecDeque<BranchRead>>,
    /// What the `dolf-procs` worker found: the agent under each pane's shell, in arrival
    /// order.
    pub(super) procs: Mutex<procs::Found>,
    /// What the `dolf-search` worker found last, for the search bar.
    pub(super) found: Mutex<Option<search::Found>>,
    /// What the `dolf-project` threads read, for the bar over the terminal, in arrival order.
    pub(super) projects: Mutex<Vec<project::Reading>>,
    /// What the last `dolf-usage` thread read for Agent usage.
    pub(super) usage: Mutex<Option<usage::Reading>>,
    /// The window closed: a `dolf-usage` thread still reading gives up.
    pub(super) usage_stop: AtomicBool,
    /// Starter and closer threads, joined by [`Shared::shutdown`] (all are bounded).
    threads: Mutex<Vec<JoinHandle<()>>>,
    /// The closer thread finished closing every session.
    pub(super) closed: AtomicBool,
    /// `--test-panic-after-ms` elapsed: the UI thread panics on its next wake.
    #[cfg(debug_assertions)]
    pub(super) panic_now: AtomicBool,
}

impl Shared {
    /// Joins the background threads and closes every session still open (within the bound of
    /// `SessionManager::close_all`). Runs after the UI thread returned or panicked.
    pub(crate) fn shutdown(&self) {
        self.usage_stop.store(true, Ordering::Relaxed);
        let threads = std::mem::take(&mut *lock(&self.threads));
        for handle in threads {
            let _ = handle.join();
        }
        let manager = lock(&self.sessions).take();
        if let Some(mut manager) = manager {
            manager.close_all();
        }
    }

    /// Keeps `handle` for [`Shared::shutdown`], forgetting the threads that already ended (one
    /// starter and one closer per tab would otherwise pile up).
    pub(super) fn keep(&self, handle: JoinHandle<()>) {
        let mut threads = lock(&self.threads);
        threads.retain(|t| !t.is_finished());
        threads.push(handle);
    }
}

/// Runs `f` on the session `id`, if the manager still holds it.
pub(super) fn with_session<R>(
    shared: &Shared,
    id: Option<SessionId>,
    f: impl FnOnce(&Session) -> R,
) -> Option<R> {
    let id = id?;
    let sessions = lock(&shared.sessions);
    sessions.as_ref()?.get(id).map(f)
}

/// What a pane's row shows of its agent: the logo and the status.
pub(super) fn seen(track: &AgentTrack) -> (Option<usize>, Activity) {
    (track.agent(), track.activity())
}

/// The agent bookkeeping of one session event of `pane`: output and title changes
/// ask the `dolf-procs` worker which agent runs in the session; `OSC 9;4`
/// progress goes to the agent's status (taking it also lets the next progress send a new
/// event). True if what the pane's row shows changed.
pub(super) fn track_event(
    shared: &Shared,
    procs: &ProcWorker,
    term: &mut Pane,
    event: &SessionEvent,
) -> bool {
    let before = seen(&term.agent);
    let now = Instant::now();
    match event {
        SessionEvent::Output(id)
        | SessionEvent::TitleChanged(id, _)
        | SessionEvent::TitleReset(id) => {
            if matches!(event, SessionEvent::Output(_)) {
                term.agent.on_output(now);
            }
            if let Some(pid) = with_session(shared, Some(*id), Session::pid) {
                procs.request(term.id, pid);
            }
        }
        SessionEvent::Progress(id, _) => {
            if let Some(p) = with_session(shared, Some(*id), Session::take_progress).flatten() {
                term.agent.on_progress(p, now);
            }
        }
        SessionEvent::Bell(_)
        | SessionEvent::ClipboardStore(_)
        | SessionEvent::Shell(_)
        | SessionEvent::Exited(..) => {}
    }
    seen(&term.agent) != before
}
