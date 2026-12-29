//! The thread that tells the clients what changed (`dolf-access`).
//!
//! A client that hangs holds each of those calls for seconds. Here that puts off the news and not
//! the window. The thread starts with the first client and sleeps while there is nothing to tell.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Instant;

use tracing::warn;

use super::shared::{MAX_REQUESTS, Snapshot};
use super::tree::AccessId;

/// What there is to tell.
#[derive(Debug, Default)]
pub(super) struct News {
    /// The elements that were pressed.
    pub(super) pressed: Vec<AccessId>,
    /// The interface as it is now; the ones before that were not told yet do not matter.
    pub(super) now: Option<Arc<Snapshot>>,
}

#[derive(Debug, Default)]
struct Desk {
    news: Mutex<(News, bool)>,
    arrived: Condvar,
}

impl Desk {
    fn news(&self) -> MutexGuard<'_, (News, bool)> {
        self.news.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for something to tell, or until `due`, with nothing new; `None` at the end.
    fn next(&self, due: Option<Instant>) -> Option<News> {
        let quiet = |(news, ended): &mut (News, bool)| {
            !*ended && news.pressed.is_empty() && news.now.is_none()
        };
        let mut news = if let Some(due) = due {
            let wait = due.saturating_duration_since(Instant::now());
            let woken = self.arrived.wait_timeout_while(self.news(), wait, quiet);
            woken.unwrap_or_else(PoisonError::into_inner).0
        } else {
            let woken = self.arrived.wait_while(self.news(), quiet);
            woken.unwrap_or_else(PoisonError::into_inner)
        };
        (!news.1).then(|| std::mem::take(&mut news.0))
    }
}

/// Dropped, the thread ends after what it is telling. Nobody waits for it.
#[derive(Debug)]
pub(super) struct Teller(Arc<Desk>);

impl Teller {
    /// Starts the thread, which calls `tell` with what there is each time, and again, if nothing
    /// else comes before, when it asked to.
    pub(super) fn start(mut tell: impl FnMut(News) -> Option<Instant> + Send + 'static) -> Teller {
        let desk = Arc::<Desk>::default();
        let theirs = Arc::clone(&desk);
        let started = thread::Builder::new()
            .name("dolf-access".into())
            .spawn(move || {
                let mut due = None;
                while let Some(news) = theirs.next(due) {
                    due = tell(news);
                }
            });
        if let Err(err) = started {
            // The clients still read the interface, and are not told when it changes.
            warn!(code = err.raw_os_error(), "accessibility events off");
        }
        Teller(desk)
    }

    pub(super) fn changed(&self, now: Arc<Snapshot>) {
        self.0.news().0.now = Some(now);
        self.0.arrived.notify_one();
    }

    pub(super) fn pressed(&self, id: AccessId) {
        let mut news = self.0.news();
        if news.0.pressed.len() < MAX_REQUESTS {
            news.0.pressed.push(id);
        }
        drop(news);
        self.0.arrived.notify_one();
    }
}

impl Drop for Teller {
    fn drop(&mut self) {
        self.0.news().1 = true;
        self.0.arrived.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::super::tree::Tree;
    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    fn snapshot(scale: f64) -> Arc<Snapshot> {
        Arc::new(Snapshot {
            tree: Tree::default(),
            scale,
        })
    }

    #[test]
    fn a_client_that_hangs_holds_the_news_and_not_the_window() {
        let (told, hears) = mpsc::channel();
        let (answer, answers) = mpsc::channel::<()>();
        let teller = Teller::start(move |news| {
            let _ = told.send((news.pressed.len(), news.now.map(|now| now.scale)));
            let _ = answers.recv_timeout(LONG);
            None
        });
        teller.changed(snapshot(1.0));
        assert_eq!(hears.recv_timeout(LONG), Ok((0, Some(1.0))));
        // It does not answer, and meanwhile the window goes on.
        let start = Instant::now();
        for n in 0..1000_u16 {
            teller.changed(snapshot(f64::from(n)));
            teller.pressed(AccessId(1));
        }
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(hears.try_recv().is_err());
        // Then it gets the last of it only.
        answer.send(()).unwrap();
        assert_eq!(hears.recv_timeout(LONG), Ok((MAX_REQUESTS, Some(999.0))));
        // Without it, the thread ends.
        drop(teller);
        answer.send(()).unwrap();
        let end = Err(mpsc::RecvTimeoutError::Disconnected);
        assert_eq!(hears.recv_timeout(LONG), end);
    }

    #[test]
    fn it_is_called_again_when_it_asked_to_and_then_sleeps() {
        const WAIT: Duration = Duration::from_millis(100);
        let (told, hears) = mpsc::channel();
        let teller = Teller::start(move |news| {
            let news = news.now.is_some();
            let _ = told.send((news, Instant::now()));
            news.then(|| Instant::now() + WAIT)
        });
        teller.changed(snapshot(1.0));
        let (news, first) = hears.recv_timeout(LONG).unwrap();
        assert!(news);
        let (news, second) = hears.recv_timeout(LONG).unwrap();
        assert!(!news && second - first >= WAIT);
        assert!(hears.recv_timeout(3 * WAIT).is_err());
    }
}
