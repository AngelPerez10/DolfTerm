use std::sync::atomic::Ordering;

use dolf_project::Changes;
use dolf_ui::PaneId;

use super::*;
use crate::app::tabs::TabId;
use crate::app::tabs::tests::{area, side_by_side};

const ONE: &str = r"C:\one";
const TWO: &str = r"C:\two";

/// Two panes side by side, a clock in milliseconds and the readings.
struct Window {
    projects: Projects,
    tabs: Tabs,
    tab: TabId,
    left: PaneId,
    right: PaneId,
    start: Instant,
}

impl Window {
    /// The shells of the panes are in these folders; the right one has the focus.
    fn new(left: &str, right: &str) -> Window {
        let (tabs, tab, a, b) = side_by_side(area(1200, 600));
        let mut window = Window {
            projects: Projects {
                settings: Some(Settings::OfUser),
                schedule: Schedule::default(),
                home: None,
            },
            tabs,
            tab,
            left: a,
            right: b,
            start: Instant::now(),
        };
        window.pane(a).cwd = Some(left.into());
        window.pane(b).cwd = Some(right.into());
        window
    }

    fn pane(&mut self, id: PaneId) -> &mut Pane {
        self.tabs.pane_mut(self.tab, id).unwrap()
    }

    /// The pane with the focus gets the whole tab, or goes back to its place.
    fn maximize(&mut self, maximized: bool) {
        let term = self.tabs.by_id(self.tab).unwrap().terminal_mut().unwrap();
        term.set_maximized(maximized);
    }

    fn next(&mut self, ms: u64) -> Option<Start> {
        self.next_if(true, ms)
    }

    fn next_if(&mut self, seen: bool, ms: u64) -> Option<Start> {
        let now = self.start + Duration::from_millis(ms);
        self.projects.next(&mut self.tabs, seen, now)
    }

    /// The reading that starts after the calm.
    fn read(&mut self, ms: u64) -> Start {
        assert!(self.next(ms).is_none());
        self.next(ms + 300).unwrap()
    }

    fn end(
        &mut self,
        start: &Start,
        ms: u64,
        took: u64,
        project: impl Into<Option<Project>>,
    ) -> bool {
        let reading = Reading {
            id: start.id,
            folder: start.folder.clone(),
            took: Duration::from_millis(took),
            project: project.into(),
        };
        let now = self.start + Duration::from_millis(ms);
        self.projects.end(&mut self.tabs, &reading, now)
    }

    fn branch(&mut self, id: PaneId) -> Option<String> {
        self.pane(id).project.view(String::new()).branch
    }
}

fn on(branch: &str) -> Project {
    Project {
        branch: Some(branch.to_owned()),
        ..Project::default()
    }
}

/// One that ran out of time with nothing found.
fn cut() -> Project {
    Project {
        changes: Some(Changes {
            files: 0,
            lines: None,
        }),
        ..Project::default()
    }
}

#[test]
fn the_panes_of_a_folder_share_its_reading() {
    let mut w = Window::new(ONE, ONE);
    let (left, right) = (w.left, w.right);
    let start = w.read(0);
    assert_eq!(start.folder, Path::new(ONE));
    assert!(w.end(&start, 310, 10, on("main")));
    assert_eq!(w.branch(left).as_deref(), Some("main"));
    assert_eq!(w.branch(right).as_deref(), Some("main"));
    // Focusing the other one reads nothing.
    assert!(w.tabs.focus(0, left));
    assert!(w.next(1000).is_none());
    assert_eq!(w.projects.due(), None);
}

#[test]
fn a_reading_is_only_for_the_panes_in_its_folder() {
    let mut w = Window::new(ONE, TWO);
    let (left, right) = (w.left, w.right);
    let start = w.read(0);
    assert_eq!(start.folder, Path::new(TWO), "the focused one goes first");
    assert!(w.end(&start, 310, 10, on("two")));
    assert_eq!(w.branch(left), None);
    assert_eq!(w.branch(right).as_deref(), Some("two"));
    // The other one is seen too: it comes next.
    let start = w.next(310).unwrap();
    assert_eq!(start.folder, Path::new(ONE));
    // Its shell went away meanwhile: what comes is of another folder.
    w.pane(left).cwd = Some(TWO.into());
    assert!(!w.end(&start, 1310, 10, on("one")));
    assert_eq!(w.branch(left), None);
}

/// With the right pane maximized, nothing is read of the left one.
#[test]
fn what_no_header_shows_is_not_read_and_asks_for_no_frame() {
    let mut w = Window::new(ONE, TWO);
    w.maximize(true);
    let start = w.read(0);
    assert_eq!(start.folder, Path::new(TWO));
    assert!(w.end(&start, 310, 10, on("two")));
    assert!(w.next(2000).is_none());
    assert_eq!(w.projects.due(), None);
    // The same as before asks for none either.
    let right = w.right;
    w.pane(right).project.touch();
    let start = w.read(2000);
    assert!(!w.end(&start, 2310, 10, on("two")));
    // Restored, the left one is read; behind again, what it says is not seen yet.
    w.maximize(false);
    let start = w.read(3000);
    assert_eq!(start.folder, Path::new(ONE));
    w.maximize(true);
    assert!(!w.end(&start, 3310, 10, on("one")));
    let left = w.left;
    assert_eq!(w.branch(left).as_deref(), Some("one"));
}

#[test]
fn a_reading_that_was_stopped_is_done_again() {
    let mut w = Window::new(ONE, TWO);
    let (left, right) = (w.left, w.right);
    w.maximize(true);
    let two = w.read(0);
    // Another pane has the whole tab: the one that is read is not seen any more.
    assert!(w.tabs.focus(0, left));
    w.maximize(true);
    let one = w.read(310);
    assert!(two.stop.load(Ordering::Relaxed));
    assert!(w.end(&one, 620, 10, on("one")));
    // What it found until it was stopped is not said.
    assert!(!w.end(&two, 700, 400, on("half")));
    assert_eq!(w.branch(right), None);
    w.maximize(false);
    assert_eq!(w.read(1000).folder, Path::new(TWO));
}

#[test]
fn a_window_that_is_not_seen_reads_nothing() {
    let mut w = Window::new(ONE, ONE);
    assert!(w.next_if(false, 0).is_none());
    assert_eq!(w.projects.due(), None);
    assert!(w.next_if(false, 1000).is_none());
    // Seen again, it does.
    assert_eq!(w.read(1000).folder, Path::new(ONE));
}

#[test]
fn a_measurement_run_reads_nothing() {
    let mut w = Window::new(ONE, ONE);
    w.projects.settings = None;
    assert!(w.next(0).is_none());
    assert_eq!(w.projects.due(), None);
}

#[test]
fn a_reading_without_time_is_repeated_once() {
    let mut w = Window::new(ONE, ONE);
    let right = w.right;
    let start = w.read(0);
    assert!(w.end(&start, 2300, 2000, cut()));
    // After its rest.
    assert!(w.next(2300).is_none());
    assert_eq!(
        w.projects.due(),
        Some(w.start + Duration::from_millis(10_300))
    );
    let start = w.next(10_300).unwrap();
    assert!(!w.end(&start, 12_300, 2000, cut()));
    assert!(w.next(60_000).is_none());
    assert_eq!(w.projects.due(), None, "it never has enough time");
    // Until something may have changed it.
    w.pane(right).project.touch();
    let start = w.read(60_000);
    assert!(w.end(&start, 60_310, 10, on("main")));
    assert!(w.next(70_000).is_none());
    // Too many files is not a lack of time.
    w.pane(right).project.touch();
    let start = w.read(70_000);
    assert!(w.end(&start, 70_310, 10, cut()));
    assert!(w.next(80_000).is_none());
    assert_eq!(w.projects.due(), None);
}

#[test]
fn a_reading_that_failed_waits_for_something_else_to_happen() {
    let mut w = Window::new(ONE, ONE);
    let right = w.right;
    let start = w.read(0);
    assert!(w.end(&start, 310, 10, on("main")));
    w.pane(right).project.touch();
    let start = w.read(1000);
    assert!(!w.end(&start, 1310, 10, None));
    assert_eq!(w.branch(right).as_deref(), Some("main"));
    assert!(w.next(5000).is_none());
    assert_eq!(w.projects.due(), None);
}

#[test]
fn nothing_of_a_reading_gets_to_a_log() {
    let reading = Reading {
        id: 1,
        folder: ONE.into(),
        took: Duration::ZERO,
        project: Some(on("main")),
    };
    let said = format!("{reading:?}");
    assert!(!said.contains("one") && !said.contains("main"), "{said}");
}
