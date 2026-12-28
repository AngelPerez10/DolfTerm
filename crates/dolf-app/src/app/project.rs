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
//! asks. The thread hands its result over through [`Shared::project`] and ends. It is detached: a
//! slow disk must not hold up closing the window. Its priority is the normal one: below it, next to
//! a build that keeps every core busy, a small repository would take all the time there is and
//! come out half read.
//!
//! Only counts and milliseconds are logged, never a folder or a branch (D24).

mod pane;
mod readings;
mod schedule;
mod settings;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use dolf_project::Limits;
use dolf_ui::ProjectView;
use dolf_window::{Control, Waker};
use tracing::{debug, warn};

use super::{Shared, Terminal, lock};
pub(crate) use pane::PaneProject;
use pane::folder_label;
pub(crate) use readings::{Projects, Reading};
use schedule::Start;
use settings::Settings;

/// Does the reading `start` on a thread of its own.
fn spawn(shared: &Arc<Shared>, waker: &Waker, settings: Settings, start: Start) {
    let Start { id, folder, stop } = start;
    let started = Instant::now();
    let deliver = {
        let (shared, waker) = (Arc::clone(shared), waker.clone());
        move |folder, project| {
            lock(&shared.projects).push(Reading {
                id,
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
        let seen = !self.minimized && !self.closing;
        let start = self.projects.next(&mut self.tabs, seen, Instant::now());
        if let (Some(start), Some(settings)) = (start, &self.projects.settings) {
            spawn(&self.shared, &self.waker, settings.clone(), start);
        }
    }

    /// Something that is not in a pane may have changed any project.
    pub(super) fn touch_projects(&mut self) {
        for (_, pane) in self.tabs.panes_mut() {
            pane.project.touch();
        }
    }

    /// Takes the readings that ended, if any, to the panes in their folders.
    pub(super) fn on_project(&mut self) -> Control {
        let ended = std::mem::take(&mut *lock(&self.shared.projects));
        let mut redraw = false;
        for reading in ended {
            let changes = reading.project.as_ref().and_then(|p| p.changes);
            debug!(
                read = reading.project.is_some(),
                files = changes.map(|changes| changes.files),
                ms = reading.took.as_millis(),
                "project read"
            );
            redraw |= self.projects.end(&mut self.tabs, &reading, Instant::now());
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
        super::test_host::answer(dir, "project.txt", &text);
    }
}
