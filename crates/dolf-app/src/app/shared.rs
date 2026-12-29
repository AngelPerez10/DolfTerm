//! What the worker threads leave for the UI thread.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dolf_session::{CLOSE_LIMIT, Session, SessionEvent, SessionId, SessionManager};
use dolf_ui::PaneId;
use tracing::warn;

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

/// Most time that the end of the application waits for the threads still working: a session that
/// starts just then is closed, and there may be another one closing.
const END_LIMIT: Duration = Duration::from_secs(2 * CLOSE_LIMIT.as_secs());
/// Between two looks at the threads that have not ended.
const END_POLL: Duration = Duration::from_millis(5);

/// Joins `threads` until `limit` passes; how many are left behind, which end with the process.
fn join_within(threads: Vec<JoinHandle<()>>, limit: Duration) -> usize {
    let until = Instant::now() + limit;
    let mut left = 0;
    for handle in threads {
        while !handle.is_finished() && Instant::now() < until {
            thread::sleep(END_POLL);
        }
        if handle.is_finished() {
            let _ = handle.join();
        } else {
            left += 1;
        }
    }
    left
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
    /// A `dolf-usage` thread got new limits of a plan: they are to be read.
    pub(super) plan_read: AtomicBool,
    /// The window closed: a `dolf-usage` thread still reading gives up.
    pub(super) usage_stop: AtomicBool,
    /// Starter and closer threads, joined by [`Shared::shutdown`]. All are bounded but a start,
    /// which may wait for a folder of the network.
    threads: Mutex<Vec<JoinHandle<()>>>,
    /// The closer thread finished closing every session.
    pub(super) closed: AtomicBool,
    /// `--test-panic-after-ms` elapsed: the UI thread panics on its next wake.
    #[cfg(debug_assertions)]
    pub(super) panic_now: AtomicBool,
}

impl Shared {
    /// Joins the background threads (within [`END_LIMIT`]) and closes every session still open
    /// (within the bound of `SessionManager::close_all`). Runs after the UI thread returned or panicked.
    pub(crate) fn shutdown(&self) {
        self.usage_stop.store(true, Ordering::Relaxed);
        let threads = std::mem::take(&mut *lock(&self.threads));
        let left = join_within(threads, END_LIMIT);
        if left > 0 {
            warn!(left, "threads still working at the end");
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn the_end_does_not_wait_for_a_thread_that_is_stuck() {
        let (release, stuck) = mpsc::channel::<()>();
        let threads = vec![
            thread::spawn(move || {
                let _ = stuck.recv();
            }),
            thread::spawn(|| ()),
            thread::spawn(|| panic!("a test panic")),
        ];
        let started = Instant::now();
        assert_eq!(join_within(threads, Duration::from_millis(300)), 1);
        assert!(started.elapsed() < Duration::from_secs(5));
        drop(release);
        assert_eq!(join_within(vec![thread::spawn(|| ())], END_LIMIT), 0);
    }
}
