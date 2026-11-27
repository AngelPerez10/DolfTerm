//! A one-shot deadline scheduler: the `dolf-deadline` thread wakes the UI once when the
//! deadline set last arrives. Without a deadline it blocks in `recv()` with no timeout, so it
//! never wakes at rest (spec: concrete deadlines, no periodic timers).
// Wired into the app by the next step (Task 5); until then only the tests use it.
#![cfg_attr(not(test), allow(dead_code))]

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Instant;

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
        let thread = thread::Builder::new()
            .name("dolf-deadline".into())
            .spawn(move || {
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
                            next = None;
                            wake();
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
            // The thread only ends when `tx` is dropped, so the send cannot fail before.
            let _ = tx.send(at);
        }
    }
}

impl Drop for Deadlines {
    fn drop(&mut self) {
        drop(self.tx.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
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
        let start = Instant::now();
        d.set(Some(start + Duration::from_millis(50)));
        let woke = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(woke >= start + Duration::from_millis(50));
        // Once: nothing more without a new deadline.
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        // A deadline replaced by none never fires.
        d.set(Some(Instant::now() + Duration::from_millis(50)));
        d.set(None);
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        // A later deadline replaces an earlier one: one wake, at the later time.
        let t = Instant::now();
        d.set(Some(t + Duration::from_millis(20)));
        d.set(Some(t + Duration::from_millis(120)));
        let woke = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(woke >= t + Duration::from_millis(120));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        // A past deadline wakes at once.
        d.set(Some(t));
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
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
