//! The `dolf-search` thread: it goes through a session's history in bounded pieces, letting go of
//! the terminal between two of them, and hands the matches over. It starts with the first search
//! and blocks while there is nothing to search.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use dolf_session::SessionId;
use dolf_term::{LiteralPattern, SearchScan, TextMatch};

/// Rest between two pieces: the terminal's lock is not fair, so without it the threads that wait
/// for it (the output, the UI) could starve.
const REST: Duration = Duration::from_micros(200);

/// What a search found.
#[derive(Debug)]
pub(crate) struct Found {
    /// The number [`SearchWorker::ask`] gave the search.
    pub(crate) generation: u64,
    /// From the newest to the oldest.
    pub(crate) matches: Vec<TextMatch>,
    pub(crate) truncated: bool,
    /// They are on the alternate screen.
    pub(crate) alternate: bool,
}

impl Found {
    /// What the search `generation` found with `scan`.
    pub(crate) fn new(generation: u64, scan: SearchScan) -> Found {
        Found {
            generation,
            truncated: scan.is_truncated(),
            alternate: scan.is_alternate(),
            matches: scan.into_matches(),
        }
    }
}

#[derive(Debug)]
struct Request {
    generation: u64,
    session: SessionId,
    pattern: LiteralPattern,
}

/// The handle of the thread. Dropping it stops the search in progress and ends the thread.
#[derive(Debug)]
pub(crate) struct SearchWorker {
    tx: Sender<Request>,
    /// The number of the search wanted now: the thread leaves any other one.
    wanted: Arc<AtomicU64>,
}

impl SearchWorker {
    /// Starts the thread. `step` goes through the next piece of a scan of a session, `false` if
    /// the session is gone; `deliver` gets the result of every search that was not replaced.
    pub(crate) fn spawn(
        mut step: impl FnMut(SessionId, &mut SearchScan) -> bool + Send + 'static,
        deliver: impl Fn(Found) + Send + 'static,
    ) -> io::Result<(SearchWorker, JoinHandle<()>)> {
        let (tx, rx) = mpsc::channel::<Request>();
        let wanted = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&wanted);
        let thread = thread::Builder::new()
            .name("dolf-search".into())
            .spawn(move || {
                for request in rx {
                    let is_wanted = || current.load(Ordering::Acquire) == request.generation;
                    let mut scan = SearchScan::new(request.pattern);
                    while is_wanted() && !scan.is_done() && step(request.session, &mut scan) {
                        thread::sleep(REST);
                    }
                    if is_wanted() {
                        deliver(Found::new(request.generation, scan));
                    }
                }
            })?;
        Ok((SearchWorker { tx, wanted }, thread))
    }

    /// Searches `session` for `pattern` in place of any search before; the search's number, or
    /// `None` if the thread is gone.
    pub(crate) fn ask(&self, session: SessionId, pattern: LiteralPattern) -> Option<u64> {
        let generation = self.wanted.fetch_add(1, Ordering::AcqRel) + 1;
        let request = Request {
            generation,
            session,
            pattern,
        };
        self.tx.send(request).ok().map(|()| generation)
    }

    /// Stops the search in progress: nothing of it is delivered.
    pub(crate) fn cancel(&self) {
        self.wanted.fetch_add(1, Ordering::AcqRel);
    }
}

impl Drop for SearchWorker {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolf_term::{GridSize, Terminal, TerminalConfig};
    use std::sync::mpsc::Receiver;

    const WAIT: Duration = Duration::from_secs(10);

    fn pattern(text: &str) -> LiteralPattern {
        LiteralPattern::new(text).unwrap()
    }

    fn terminal(text: &str) -> Terminal {
        let mut t = Terminal::new(GridSize::new(20, 3), &TerminalConfig::default());
        t.advance(text.as_bytes());
        t
    }

    fn worker(
        step: impl FnMut(SessionId, &mut SearchScan) -> bool + Send + 'static,
    ) -> (SearchWorker, JoinHandle<()>, Receiver<Found>) {
        let (tx, rx) = mpsc::channel();
        let (worker, thread) = SearchWorker::spawn(step, move |found| {
            let _ = tx.send(found);
        })
        .unwrap();
        (worker, thread, rx)
    }

    #[test]
    fn it_delivers_the_matches_with_the_number_of_the_search() {
        let t = terminal("one two\r\none");
        let (worker, thread, rx) = worker(move |_, scan| {
            t.search_step(scan);
            true
        });
        let asked = worker.ask(SessionId(1), pattern("ONE")).unwrap();
        let found = rx.recv_timeout(WAIT).unwrap();
        assert_eq!(found.generation, asked);
        assert_eq!(found.matches.len(), 2);
        assert!(!found.truncated);
        drop(worker);
        thread.join().unwrap();
    }

    #[test]
    fn a_new_search_replaces_the_one_in_progress() {
        let t = terminal("one two");
        let (started_tx, started) = mpsc::channel();
        // The scan of session 1 never ends by itself.
        let (worker, thread, rx) = worker(move |session, scan| {
            if session == SessionId(1) {
                let _ = started_tx.send(());
            } else {
                t.search_step(scan);
            }
            true
        });
        worker.ask(SessionId(1), pattern("one")).unwrap();
        started.recv_timeout(WAIT).unwrap();
        let second = worker.ask(SessionId(2), pattern("two")).unwrap();
        let found = rx.recv_timeout(WAIT).unwrap();
        assert_eq!((found.generation, found.matches.len()), (second, 1));
        // Dropping the handle stops a search too, so the thread always ends.
        worker.ask(SessionId(1), pattern("one")).unwrap();
        drop(worker);
        thread.join().unwrap();
        assert!(rx.try_recv().is_err(), "nothing of a stopped search");
    }

    #[test]
    fn a_session_that_is_gone_ends_its_search() {
        let (worker, thread, rx) = worker(|_, _| false);
        worker.ask(SessionId(1), pattern("one")).unwrap();
        assert_eq!(rx.recv_timeout(WAIT).unwrap().matches, []);
        worker.cancel();
        drop(worker);
        thread.join().unwrap();
    }
}
