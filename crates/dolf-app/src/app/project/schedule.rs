//! When a project is read: one reading at a time, after a calm, and with a rest in between.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Wait after something may have changed, for the rest of it (a prompt that is drawn, a command
/// that goes on writing).
const CALM: Duration = Duration::from_millis(300);
/// A reading is followed by a rest of so many times what it took: in a huge repository, with a
/// prompt after another, the disk is not kept busy.
const REST: u32 = 4;

#[derive(Debug)]
struct Running {
    folder: PathBuf,
    stop: Arc<AtomicBool>,
}

#[derive(Debug, Default)]
pub(super) struct Schedule {
    running: Option<Running>,
    due: Option<Instant>,
    rest_until: Option<Instant>,
}

impl Schedule {
    /// `wanted` is the folder whose project has to be read, if any. If it is to be read `now`,
    /// returns what stops that reading; else [`Schedule::due`] says when to ask again. A reading
    /// of another folder is stopped: nobody sees it.
    pub(super) fn poll(&mut self, wanted: Option<&Path>, now: Instant) -> Option<Arc<AtomicBool>> {
        if let Some(running) = &self.running {
            if wanted.is_some_and(|folder| folder != running.folder) {
                running.stop.store(true, Ordering::Relaxed);
            }
            return None;
        }
        let Some(folder) = wanted else {
            self.due = None;
            return None;
        };
        let calm = now + CALM;
        let rest_until = self.rest_until;
        // What changes later does not put it off: a program that goes on would do it for ever.
        let due = self
            .due
            .get_or_insert_with(|| rest_until.map_or(calm, |rest| rest.max(calm)));
        if *due > now {
            return None;
        }
        self.due = None;
        let stop = Arc::new(AtomicBool::new(false));
        self.running = Some(Running {
            folder: folder.to_path_buf(),
            stop: Arc::clone(&stop),
        });
        Some(stop)
    }

    /// When to call [`Schedule::poll`] again, if nothing else happens.
    pub(super) fn due(&self) -> Option<Instant> {
        self.due
    }

    /// The reading ended `now`, after `took`; `true` if it was stopped.
    pub(super) fn finish(&mut self, now: Instant, took: Duration) -> bool {
        self.rest_until = Some(now + took * REST);
        let running = self.running.take();
        running.is_some_and(|running| running.stop.load(Ordering::Relaxed))
    }

    /// The window closes: the reading that there may be ends as soon as it can.
    pub(super) fn stop(&self) {
        if let Some(running) = &self.running {
            running.stop.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = r"C:\one";
    const TWO: &str = r"C:\two";

    /// A schedule and a clock in milliseconds.
    struct Clock(Schedule, Instant);

    impl Clock {
        fn new() -> Clock {
            Clock(Schedule::default(), Instant::now())
        }

        fn at(&self, ms: u64) -> Instant {
            self.1 + Duration::from_millis(ms)
        }

        fn poll(&mut self, wanted: Option<&str>, ms: u64) -> Option<Arc<AtomicBool>> {
            let now = self.at(ms);
            self.0.poll(wanted.map(Path::new), now)
        }

        fn finish(&mut self, ms: u64, took: u64) -> bool {
            let now = self.at(ms);
            self.0.finish(now, Duration::from_millis(took))
        }
    }

    #[test]
    fn a_reading_waits_for_the_calm_and_is_not_put_off() {
        let mut c = Clock::new();
        assert!(c.poll(Some(ONE), 0).is_none());
        assert_eq!(c.0.due(), Some(c.at(300)));
        assert!(c.poll(Some(ONE), 299).is_none());
        assert_eq!(c.0.due(), Some(c.at(300)));
        assert!(c.poll(Some(ONE), 300).is_some());
        // Nothing to wait for but the end of the reading.
        assert_eq!(c.0.due(), None);
    }

    #[test]
    fn there_is_one_reading_at_a_time_with_a_rest_in_between() {
        let mut c = Clock::new();
        c.poll(Some(ONE), 0);
        let stop = c.poll(Some(ONE), 300).unwrap();
        // It changed again: the reading goes on, and there will be another.
        assert!(c.poll(Some(ONE), 400).is_none());
        assert!(!stop.load(Ordering::Relaxed));
        assert_eq!(c.0.due(), None);
        assert!(!c.finish(500, 200));
        assert!(c.poll(Some(ONE), 500).is_none());
        assert_eq!(c.0.due(), Some(c.at(1300)));
        assert!(c.poll(Some(ONE), 1300).is_some());
        // A short one rests less than the calm.
        c.finish(1310, 10);
        c.poll(Some(ONE), 2000);
        assert_eq!(c.0.due(), Some(c.at(2300)));
    }

    #[test]
    fn a_folder_that_is_left_is_not_read() {
        let mut c = Clock::new();
        c.poll(Some(ONE), 0);
        // A view, or a pane that is up to date.
        assert!(c.poll(None, 100).is_none());
        assert_eq!(c.0.due(), None);
        assert!(c.poll(None, 1000).is_none());

        c.poll(Some(ONE), 1000);
        let stop = c.poll(Some(ONE), 1300).unwrap();
        c.poll(None, 1310);
        assert!(!stop.load(Ordering::Relaxed), "it may be shown again");
        assert!(c.poll(Some(TWO), 1320).is_none());
        assert!(stop.load(Ordering::Relaxed));
        assert!(c.finish(1330, 30));
        c.poll(Some(TWO), 1330);
        assert!(c.poll(Some(TWO), 1630).is_some());
    }

    #[test]
    fn closing_the_window_stops_the_reading() {
        let mut c = Clock::new();
        c.0.stop();
        c.poll(Some(ONE), 0);
        let stop = c.poll(Some(ONE), 300).unwrap();
        c.0.stop();
        assert!(stop.load(Ordering::Relaxed));
    }
}
