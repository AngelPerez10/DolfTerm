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

    fn poll(&mut self, wanted: Option<&str>, ms: u64) -> Option<Start> {
        self.poll_all(wanted.as_slice(), ms)
    }

    fn poll_all(&mut self, wanted: &[&str], ms: u64) -> Option<Start> {
        let now = self.at(ms);
        let wanted: Vec<_> = wanted.iter().map(Path::new).collect();
        self.0.poll(&wanted, now)
    }

    /// Reads `folder` as soon as it may from `ms` on; when it started.
    fn start(&mut self, folder: &str, ms: u64) -> (Start, u64) {
        assert!(self.poll(Some(folder), ms).is_none());
        let due = self.0.due().unwrap().duration_since(self.1);
        let due = u64::try_from(due.as_millis()).unwrap();
        (self.poll(Some(folder), due).unwrap(), due)
    }

    fn finish(&mut self, start: &Start, ms: u64, took: u64) -> bool {
        let now = self.at(ms);
        self.0.finish(start.id, now, Duration::from_millis(took))
    }

    /// Only `folder` is seen now, and has to be read.
    fn leave_for(&mut self, folder: &str) -> Option<PathBuf> {
        let folder = [Path::new(folder)];
        self.0.leave(&folder, &folder, self.1)
    }
}

fn is_stopped(start: &Start) -> bool {
    start.stop.load(Ordering::Relaxed)
}

#[test]
fn a_reading_waits_for_the_calm_and_is_not_put_off() {
    let mut c = Clock::new();
    assert!(c.poll(Some(ONE), 0).is_none());
    assert_eq!(c.0.due(), Some(c.at(300)));
    assert!(c.poll(Some(ONE), 299).is_none());
    assert_eq!(c.0.due(), Some(c.at(300)));
    let start = c.poll(Some(ONE), 300).unwrap();
    assert_eq!(start.folder, Path::new(ONE));
    // Nothing to wait for but the end of the reading.
    assert_eq!(c.0.due(), None);
}

#[test]
fn a_folder_rests_after_each_reading() {
    let mut c = Clock::new();
    let (start, _) = c.start(ONE, 0);
    // It changed again: the reading goes on, and there will be another.
    assert!(c.poll(Some(ONE), 400).is_none());
    assert_eq!(c.0.due(), None);
    assert!(!is_stopped(&start));
    assert!(c.finish(&start, 500, 200));
    let (start, at) = c.start(ONE, 500);
    assert_eq!(at, 1300);
    // A short one rests less than the calm.
    assert!(c.finish(&start, 1310, 10));
    assert_eq!(c.start(ONE, 2000).1, 2300);
}

#[test]
fn a_slow_folder_does_not_hold_up_another() {
    let mut c = Clock::new();
    let (start, _) = c.start(ONE, 0);
    assert!(c.finish(&start, 2300, 2000));
    let (start, at) = c.start(TWO, 2300);
    assert_eq!(at, 2600);
    assert!(c.finish(&start, 2610, 10));
    // Nor for ever itself: the computer was asleep for a night.
    let (start, at) = c.start(ONE, 20_000);
    let night = 8 * 3_600_000;
    assert!(c.finish(&start, at + night, night));
    assert_eq!(c.start(ONE, at + night).1, at + night + 10_000);
}

#[test]
fn a_folder_that_is_left_is_stopped_and_the_next_one_starts() {
    let mut c = Clock::new();
    let (first, _) = c.start(ONE, 0);
    // A view, or a pane that is up to date: it may be shown again.
    assert_eq!(c.0.leave(&[], &[], c.1), None);
    assert_eq!(c.leave_for(ONE), None);
    assert!(!is_stopped(&first));

    assert_eq!(c.leave_for(TWO).as_deref(), Some(Path::new(ONE)));
    assert!(is_stopped(&first));
    // The disk does not answer to the first one, and the second does not wait for it.
    let (second, at) = c.start(TWO, 310);
    assert_eq!(at, 610);
    assert!(!c.finish(&first, 620, 320), "it was stopped");
    assert!(!is_stopped(&second));
    assert!(c.finish(&second, 630, 20));
}

/// Several panes are seen: each folder is read in its turn, one at a time.
#[test]
fn what_matters_most_is_read_first_and_nothing_is_stopped_for_it() {
    let mut c = Clock::new();
    assert!(c.poll_all(&[ONE, TWO], 0).is_none());
    let one = c.poll_all(&[ONE, TWO], 300).unwrap();
    assert_eq!(one.folder, Path::new(ONE));
    // The other one waits for the end, not for its clock.
    assert!(c.poll_all(&[TWO], 310).is_none());
    assert_eq!(c.0.due(), Some(c.at(4300)), "unless the end does not come");
    let (seen, wanted) = ([Path::new(TWO), Path::new(ONE)], [Path::new(TWO)]);
    assert_eq!(c.0.leave(&seen, &wanted, c.at(4299)), None);
    assert!(!is_stopped(&one));
    assert!(c.finish(&one, 400, 90));
    // Its calm was long ago.
    let two = c.poll_all(&[TWO], 400).unwrap();
    assert_eq!(two.folder, Path::new(TWO));
    // Both changed: each has its own rest, and the first to be due is the one that is told.
    assert!(c.finish(&two, 1400, 1000));
    assert!(c.poll_all(&[TWO, ONE], 1400).is_none());
    assert_eq!(c.0.due(), Some(c.at(1700)));
    assert_eq!(
        c.poll_all(&[TWO, ONE], 1700).unwrap().folder,
        Path::new(ONE)
    );
}

/// Both panes are seen, and the folder of the first is on a disk that does not answer.
#[test]
fn a_folder_that_does_not_answer_does_not_keep_the_others_waiting() {
    let mut c = Clock::new();
    let (seen, wanted) = ([Path::new(ONE), Path::new(TWO)], [Path::new(TWO)]);
    let (one, at) = c.start(ONE, 0);
    // Alone, it has all the time it needs.
    let alone = [Path::new(ONE)];
    assert_eq!(c.0.leave(&alone, &alone, c.at(at + 60_000)), None);
    assert_eq!(c.0.due(), None);

    assert!(c.poll_all(&[TWO], at + 10).is_none());
    assert_eq!(c.0.due(), Some(c.at(at + 4000)));
    assert_eq!(c.0.leave(&seen, &wanted, c.at(at + 3999)), None);
    let left = c.0.leave(&seen, &wanted, c.at(at + 4000));
    assert_eq!(left.as_deref(), Some(Path::new(ONE)));
    assert!(is_stopped(&one));
    // It is not asked again while it does not answer: nothing is due once the other was read.
    assert!(c.poll_all(&[ONE, TWO], at + 4000).is_none());
    let two = c.poll_all(&[ONE, TWO], at + 4300).unwrap();
    assert_eq!(two.folder, Path::new(TWO));
    assert!(c.finish(&two, at + 4310, 10));
    assert!(c.poll_all(&[ONE], at + 9000).is_none());
    assert_eq!(c.0.due(), None);
    // It does at last.
    assert!(!c.finish(&one, at + 9000, 9000));
    assert_eq!(c.start(ONE, at + 9000).1, at + 9300);
}

#[test]
fn no_more_threads_than_a_few_wait_for_a_disk_that_does_not_answer() {
    let mut c = Clock::new();
    let folders = [r"Z:\1", r"Z:\2", r"Z:\3", r"Z:\4"];
    let mut held = Vec::new();
    for (i, folder) in (0_u64..).zip(&folders[..3]) {
        held.push(c.start(folder, i * 1000).0);
        assert!(c.leave_for(folders[held.len()]).is_some());
    }
    assert!(c.poll(Some(folders[3]), 5000).is_none());
    assert_eq!(c.0.due(), None, "nothing to do until one of them ends");
    assert!(!c.finish(&held[1], 9000, 8000));
    assert_eq!(c.start(folders[3], 9000).1, 9300);
}

#[test]
fn a_folder_that_nobody_sees_any_more_is_not_read() {
    let mut c = Clock::new();
    c.poll(Some(ONE), 0);
    assert!(c.poll(None, 100).is_none());
    assert_eq!(c.0.due(), None);
    assert!(c.poll(None, 1000).is_none());
    // Its calm starts again, as that of another folder does.
    assert_eq!(c.start(ONE, 1000).1, 1300);
    let mut c = Clock::new();
    c.poll(Some(ONE), 0);
    assert_eq!(c.start(TWO, 200).1, 500);
}

#[test]
fn closing_the_window_stops_the_reading() {
    let mut c = Clock::new();
    c.0.stop();
    let (start, _) = c.start(ONE, 0);
    c.0.stop();
    assert!(is_stopped(&start));
}
