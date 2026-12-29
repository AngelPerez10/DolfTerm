//! Which folder is read, and which panes get what a reading said.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dolf_platform::paths;
use dolf_project::{Limits, Project};

use super::schedule::{Schedule, Start};
use super::settings::Settings;
use crate::Options;
use crate::app::tabs::{Pane, Tabs};

/// What a reading ended with. It is not printed: a folder and a branch never get to a log (D24).
pub(crate) struct Reading {
    pub(super) id: u64,
    pub(super) folder: PathBuf,
    pub(super) took: Duration,
    /// `None` if it was stopped, or if it failed.
    pub(super) project: Option<Project>,
}

impl std::fmt::Debug for Reading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reading").finish_non_exhaustive()
    }
}

impl Reading {
    /// Whether it had no time for all there is: the disk is slow, or the computer was busy.
    fn is_cut(&self) -> bool {
        let changes = self.project.as_ref().and_then(|project| project.changes);
        self.took >= Limits::default().time && changes.is_some_and(|c| c.is_partial())
    }
}

/// The readings of the projects of the panes.
pub(crate) struct Projects {
    pub(super) settings: Option<Settings>,
    schedule: Schedule,
    /// The folder of the user.
    pub(super) home: Option<PathBuf>,
}

// Its folders do not get to a log either.
impl std::fmt::Debug for Projects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Projects").finish_non_exhaustive()
    }
}

impl Projects {
    pub(crate) fn new(options: &Options) -> Projects {
        Projects {
            settings: Settings::new(options),
            schedule: Schedule::default(),
            home: paths::home_dir(),
        }
    }

    /// When the next reading starts, if there is one to start.
    pub(in crate::app) fn due(&self) -> Option<Instant> {
        self.schedule.due()
    }

    /// The window closes.
    pub(in crate::app) fn stop(&mut self) {
        self.schedule.stop();
    }

    /// The reading to start `now`, if a header needs one, the focused pane's first; `seen` is
    /// whether the window is.
    pub(super) fn next(&mut self, tabs: &mut Tabs, seen: bool, now: Instant) -> Option<Start> {
        let settings = self.settings.as_ref()?;
        let (mut shown, mut wanted) = (Vec::new(), Vec::new());
        for pane in tabs.seen().filter(|_| seen) {
            let Some(folder) = pane.cwd.as_deref() else {
                continue;
            };
            shown.push(folder);
            let asked = pane.project.is_stale() && !wanted.contains(&folder);
            if asked && settings.may_read(folder) {
                wanted.push(folder);
            }
        }
        let left = self.schedule.leave(&shown, &wanted, now);
        let start = self.schedule.poll(&wanted, now);
        if let Some(folder) = left {
            in_folder(tabs, &folder).for_each(|pane| pane.project.touch());
        }
        if let Some(start) = &start {
            in_folder(tabs, &start.folder).for_each(|pane| pane.project.reading());
        }
        start
    }

    /// Takes to the panes in its folder what `reading` said when it ended, `now`; `true` if a
    /// header that is seen says another thing.
    pub(super) fn end(&mut self, tabs: &mut Tabs, reading: &Reading, now: Instant) -> bool {
        if !self.schedule.finish(reading.id, now, reading.took) {
            return false;
        }
        // One that failed waits until something else happens.
        let Some(project) = &reading.project else {
            return false;
        };
        let shown: Vec<_> = tabs.seen().map(|pane| pane.id).collect();
        let mut redraw = false;
        for pane in in_folder(tabs, &reading.folder) {
            redraw |= pane.project.set(project, reading.is_cut()) && shown.contains(&pane.id);
        }
        redraw
    }
}

fn in_folder<'a>(tabs: &'a mut Tabs, folder: &'a Path) -> impl Iterator<Item = &'a mut Pane> {
    let panes = tabs.panes_mut().map(|(_, pane)| pane);
    panes.filter(move |pane| pane.cwd.as_deref() == Some(folder))
}

#[cfg(test)]
mod tests;
