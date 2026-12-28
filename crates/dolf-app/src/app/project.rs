//! The project of the folder of the focused pane, for the bar over the terminal (spec §6.7).
//!
//! `dolf_project` reads it (security rule S29) on a `dolf-project` thread, and only after
//! something that may have changed it:
//!
//! - its shell showed a prompt or went to another folder;
//! - an agent ended its turn;
//! - the window got the focus: the user may come from an editor.
//!
//! Nothing is read of a pane that is not seen, until it is, nor while nothing happens: no clock
//! asks. The thread runs below the normal priority, hands its result over through
//! [`Shared::project`] and ends. It is detached: a slow disk must not hold up closing the window.
//!
//! Only counts and milliseconds are logged, never a folder or a branch (D24).

mod pane;
mod schedule;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use dolf_platform::{RealSystem, paths};
use dolf_project::{Limits, Project, UserFiles};
use dolf_ui::ProjectView;
use dolf_window::{Control, Waker};
use tracing::{debug, warn};

use super::{Shared, Terminal, lock};
use crate::Options;
pub(crate) use pane::PaneProject;
use pane::folder_label;
use schedule::Schedule;

/// Where the settings of git that are not in a repository are.
#[derive(Clone, Debug)]
enum Settings {
    OfUser,
    /// In a folder of a test, which never reads the user's.
    #[cfg(debug_assertions)]
    In(PathBuf),
}

impl Settings {
    /// `None` in a measurement run (`--metrics-dir`), which must not depend on the folder it runs
    /// in: nothing is read then.
    fn new(options: &Options) -> Option<Settings> {
        if options.metrics_dir.is_some() {
            return None;
        }
        #[cfg(debug_assertions)]
        if let Some(dir) = options
            .test_host_dir
            .as_ref()
            .or(options.test_state_dir.as_ref())
        {
            return Some(Settings::In(dir.join("home")));
        }
        Some(Settings::OfUser)
    }

    fn find(&self) -> UserFiles {
        match self {
            Settings::OfUser => UserFiles::find(&RealSystem, paths::home_dir().as_deref()),
            #[cfg(debug_assertions)]
            Settings::In(home) => UserFiles::in_folders(None, Some(home)),
        }
    }
}

/// What a reading ended with.
#[derive(Debug)]
pub(crate) struct Reading {
    folder: PathBuf,
    took: Duration,
    /// `None` if it was stopped, or if it failed.
    project: Option<Project>,
}

/// The readings of the projects.
#[derive(Debug)]
pub(crate) struct Projects {
    settings: Option<Settings>,
    schedule: Schedule,
    /// The folder of the user.
    home: Option<PathBuf>,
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
    pub(super) fn due(&self) -> Option<Instant> {
        self.schedule.due()
    }

    pub(super) fn stop(&self) {
        self.schedule.stop();
    }
}

/// Reads the project of `folder` on a thread of its own.
fn spawn(
    shared: &Arc<Shared>,
    waker: &Waker,
    settings: Settings,
    folder: PathBuf,
    stop: Arc<AtomicBool>,
) {
    let started = Instant::now();
    let deliver = {
        let (shared, waker) = (Arc::clone(shared), waker.clone());
        move |folder, project| {
            *lock(&shared.project) = Some(Reading {
                folder,
                took: started.elapsed(),
                project,
            });
            waker.wake();
        }
    };
    let (failed, failed_folder) = (deliver.clone(), folder.clone());
    let spawned = thread::Builder::new()
        .name("dolf-project".into())
        .spawn(move || {
            dolf_platform::time::lower_thread_priority();
            let read = || dolf_project::read(&folder, &settings.find(), &Limits::default(), &stop);
            // The panic hook logs where.
            let project = catch_unwind(AssertUnwindSafe(read)).unwrap_or_default();
            deliver(folder, project);
        });
    if let Err(err) = spawned {
        warn!(code = err.raw_os_error(), "project reader not started");
        failed(failed_folder, None);
    }
}

impl Terminal {
    /// After every event: starts the reading that is due, if the bar needs one.
    pub(super) fn check_project(&mut self) {
        let Some(settings) = &self.projects.settings else {
            return;
        };
        let seen = !self.minimized && !self.closing;
        let pane = self.tabs.focused_pane().filter(|_| seen);
        let wanted = pane
            .filter(|pane| pane.project.is_stale())
            .and_then(|pane| pane.cwd.clone());
        let schedule = &mut self.projects.schedule;
        let Some(stop) = schedule.poll(wanted.as_deref(), Instant::now()) else {
            return;
        };
        let Some(folder) = wanted else {
            return;
        };
        for (_, pane) in self.tabs.panes_mut() {
            if pane.cwd.as_ref() == Some(&folder) {
                pane.project.reading();
            }
        }
        spawn(&self.shared, &self.waker, settings.clone(), folder, stop);
    }

    /// Something that is not in a pane may have changed any project.
    pub(super) fn touch_projects(&mut self) {
        for (_, pane) in self.tabs.panes_mut() {
            pane.project.touch();
        }
    }

    /// Takes the reading that ended, if any, to the panes in its folder.
    pub(super) fn on_project(&mut self) -> Control {
        let Some(reading) = lock(&self.shared.project).take() else {
            return Control::Idle;
        };
        let schedule = &mut self.projects.schedule;
        let stopped = schedule.finish(Instant::now(), reading.took);
        let changes = reading.project.as_ref().and_then(|p| p.changes);
        debug!(
            stopped,
            read = reading.project.is_some(),
            files = changes.map(|changes| changes.files),
            ms = reading.took.as_millis(),
            "project read"
        );
        let shown = self.tabs.focused_pane().map(|pane| pane.id);
        let mut redraw = false;
        for (_, pane) in self.tabs.panes_mut() {
            if pane.cwd.as_ref() != Some(&reading.folder) {
                continue;
            }
            match &reading.project {
                Some(project) => {
                    redraw |= pane.project.set(project) && shown == Some(pane.id);
                }
                // One that failed waits until something else happens.
                None if stopped => pane.project.touch(),
                None => {}
            }
        }
        if redraw { self.redraw() } else { Control::Idle }
    }

    /// What the bar over the active terminal says; `None` in a view.
    pub(super) fn project_view(&self) -> Option<ProjectView> {
        let pane = self.tabs.focused_pane()?;
        let folder = match &pane.cwd {
            Some(folder) => folder_label(folder, self.projects.home.as_deref()),
            None => pane.folder.clone(),
        };
        Some(pane.project.view(folder))
    }

    /// Test command 15 (debug builds with `--test-host-dir` only): writes what the bar says of the
    /// project to `project.txt` in the test host's folder, without its folder or its branch.
    #[cfg(debug_assertions)]
    pub(super) fn dump_project(&self) {
        let (Some(dir), Some(pane)) = (&self.rows_dir, self.tabs.focused_pane()) else {
            return;
        };
        let known = pane.project.known();
        let text = format!(
            "language={:?} branch={} changes={:?}\n",
            known.language,
            known.branch.is_some(),
            known.changes
        );
        // Written whole, then renamed, so a reader never sees half of it.
        let part = dir.join("project.txt.tmp");
        let written = std::fs::write(&part, text)
            .and_then(|()| std::fs::rename(&part, dir.join("project.txt")));
        if let Err(err) = written {
            debug!(kind = ?err.kind(), "project not written");
        }
    }
}
