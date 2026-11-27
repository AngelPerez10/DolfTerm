//! A one-shot deadline scheduler: the `dolf-deadline` thread wakes the UI once when the
//! deadline set last arrives. Without a deadline it blocks in `recv()` with no timeout, so it
//! never wakes at rest (spec: concrete deadlines, no periodic timers).
// Wired into the app by the next step (Task 5); until then only the tests use it.
#![cfg_attr(not(test), allow(dead_code))]

use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use tracing::warn;

/// The thread's name, also the only thing its logs carry.
const THREAD: &str = "dolf-deadline";

/// The handle of the `dolf-deadline` thread. Dropping it ends and joins the thread (bounded: the
/// thread is always waiting on the channel).
#[derive(Debug)]
pub(crate) struct Deadlines {
    tx: Option<Sender<Option<Instant>>>,
    thread: Option<JoinHandle<()>>,
}

impl Deadlines {
    /// Starts the thread; `wake` runs on it once per deadline that arrives (in the app,
    /// `Waker::wake`).
    pub(crate) fn spawn(wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel::<Option<Instant>>();
        let thread = thread::Builder::new().name(THREAD.into()).spawn(move || {
            let mut next: Option<Instant> = None;
            loop {
                let got = match next {
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(at) => match at.checked_duration_since(Instant::now()) {
                        Some(wait) if !wait.is_zero() => rx.recv_timeout(wait),
                        _ => Err(RecvTimeoutError::Timeout),
                    },
                };
                match got {
                    Ok(at) => next = at,
                    Err(RecvTimeoutError::Timeout) => {
                        // A `set` already queued replaces the deadline that came due: the
                        // latest one wins, and it is looked at again before any wake.
                        match latest(&rx) {
                            Drained::Latest(at) => next = at,
                            Drained::Nothing => {
                                next = None;
                                wake();
                            }
                            // The handle is gone: shutting down, no wake needed.
                            Drained::Gone => return,
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        })?;
        Ok(Self {
            tx: Some(tx),
            thread: Some(thread),
        })
    }

    /// Replaces the pending deadline: the thread wakes the UI once at `at` (at once if it is
    /// past), or never with None.
    pub(crate) fn set(&self, at: Option<Instant>) {
        if let Some(tx) = &self.tx {
            // Fails only if the thread ended early (its `wake` panicked).
            if tx.send(at).is_err() {
                warn!(thread = THREAD, "deadline thread gone; deadline dropped");
            }
        }
    }
}

impl Drop for Deadlines {
    fn drop(&mut self) {
        drop(self.tx.take());
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            warn!(thread = THREAD, "thread panicked");
        }
    }
}

/// What [`latest`] found in the channel.
#[derive(Debug, PartialEq, Eq)]
enum Drained {
    /// Nothing was queued.
    Nothing,
    /// The last value queued.
    Latest(Option<Instant>),
    /// The sender was dropped (a gone sender wins over queued values: the thread is ending).
    Gone,
}

/// The last of the values already queued on `rx`, if any (without waiting).
fn latest(rx: &Receiver<Option<Instant>>) -> Drained {
    let mut last = Drained::Nothing;
    loop {
        match rx.try_recv() {
            Ok(at) => last = Drained::Latest(at),
            Err(TryRecvError::Empty) => return last,
            Err(TryRecvError::Disconnected) => return Drained::Gone,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn deadline_thread_wakes_once_per_deadline() {
        let (tx, rx) = mpsc::channel();
        let d = Deadlines::spawn(move || {
            let _ = tx.send(Instant::now());
        })
        .unwrap();
        // Deadlines of 200 ms and quiet periods of 1 s: wide margins against CI load.
        let soon = Duration::from_millis(200);
        let quiet = Duration::from_secs(1);
        let start = Instant::now();
        d.set(Some(start + soon));
        let woke = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(woke >= start + soon);
        // Once: nothing more without a new deadline.
        assert!(rx.recv_timeout(quiet).is_err());
        // A deadline replaced by none never fires.
        d.set(Some(Instant::now() + soon));
        d.set(None);
        assert!(rx.recv_timeout(quiet).is_err());
        // A later deadline replaces an earlier one: one wake, at the later time.
        let t = Instant::now();
        d.set(Some(t + soon));
        d.set(Some(t + 2 * soon));
        let woke = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(woke >= t + 2 * soon);
        assert!(rx.recv_timeout(quiet).is_err());
        // A past deadline wakes at once.
        d.set(Some(t));
        assert!(rx.recv_timeout(Duration::from_secs(10)).is_ok());
        assert!(rx.recv_timeout(quiet).is_err());
    }

    #[test]
    fn latest_queued_value_wins() {
        let (tx, rx) = mpsc::channel::<Option<Instant>>();
        assert_eq!(latest(&rx), Drained::Nothing);
        let t = Instant::now();
        tx.send(Some(t)).unwrap();
        tx.send(None).unwrap();
        assert_eq!(latest(&rx), Drained::Latest(None));
        tx.send(None).unwrap();
        tx.send(Some(t)).unwrap();
        assert_eq!(latest(&rx), Drained::Latest(Some(t)));
        assert_eq!(latest(&rx), Drained::Nothing);
        // A gone sender wins over queued values: the thread is shutting down.
        tx.send(Some(t)).unwrap();
        drop(tx);
        assert_eq!(latest(&rx), Drained::Gone);
    }

    #[test]
    fn deadline_thread_ends_when_dropped() {
        let (tx, rx) = mpsc::channel::<()>();
        let d = Deadlines::spawn(move || {
            let _ = tx.send(());
        })
        .unwrap();
        d.set(Some(Instant::now() + Duration::from_secs(3600)));
        let start = Instant::now();
        // Drop joins the thread: it must end at once, not at the deadline.
        drop(d);
        assert!(start.elapsed() < Duration::from_secs(5));
        // The closure (and its sender) went with the thread.
        assert!(matches!(rx.recv(), Err(mpsc::RecvError)));
    }
}
