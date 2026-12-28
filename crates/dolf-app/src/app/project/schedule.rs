//! When a project is read: one reading at a time, after a calm, and with a rest in between.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Wait after something may have changed, for the rest of it (a prompt that is drawn, a command
/// that goes on writing).
const CALM: Duration = Duration::from_millis(300);
/// A folder rests so many times what it took to read: in a huge repository, with a prompt after
/// another, the disk is not kept busy.
const REST: u32 = 4;
/// But no longer than this: it may have taken so much because the computer was asleep.
const MAX_REST: Duration = Duration::from_secs(10);
/// How many readings may go on after being stopped. They end soon, unless the disk does not
/// answer: with so many held there, no other starts.
const MAX_LEFT: usize = 3;

/// The reading that goes on. Dropped, it is stopped: nobody waits for it any more.
struct Running {
    id: u64,
    folder: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A reading to start.
pub(super) struct Start {
    pub(super) id: u64,
    pub(super) folder: PathBuf,
    /// What stops it.
    pub(super) stop: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct Schedule {
    running: Option<Running>,
    /// The readings that were stopped and have not ended.
    left: Vec<u64>,
    last_id: u64,
    /// The folder to read next, and when.
    due: Option<(PathBuf, Instant)>,
    /// The folder read last, and until when it rests.
    rest: Option<(PathBuf, Instant)>,
}

impl Schedule {
    /// Stops the reading of a folder that is not the one `wanted` now, if there is one, and
    /// returns that folder: what it would have said is still unknown.
    pub(super) fn leave(&mut self, wanted: Option<&Path>) -> Option<PathBuf> {
        let other = |running: &mut Running| wanted.is_some_and(|folder| folder != running.folder);
        let running = self.running.take_if(other)?;
        self.left.push(running.id);
        Some(running.folder.clone())
    }

    /// `wanted` is the folder whose project has to be read, if any. Returns the reading if it is
    /// to start `now`; else [`Schedule::due`] says when to ask again.
    pub(super) fn poll(&mut self, wanted: Option<&Path>, now: Instant) -> Option<Start> {
        let busy = self.running.is_some() || self.left.len() >= MAX_LEFT;
        let Some(folder) = wanted.filter(|_| !busy) else {
            // The end of a reading asks again.
            self.due = None;
            return None;
        };
        // What changes later in the same folder does not put it off: a program that goes on would
        // do it for ever.
        let due = match &self.due {
            Some((of, due)) if of == folder => *due,
            _ => {
                let calm = now + CALM;
                let rest = self.rest.as_ref().filter(|(of, _)| of == folder);
                let due = rest.map_or(calm, |(_, until)| calm.max(*until));
                self.due = Some((folder.to_path_buf(), due));
                due
            }
        };
        if due > now {
            return None;
        }
        self.due = None;
        self.last_id += 1;
        let running = Running {
            id: self.last_id,
            folder: folder.to_path_buf(),
            stop: Arc::default(),
        };
        let start = Start {
            id: running.id,
            folder: running.folder.clone(),
            stop: Arc::clone(&running.stop),
        };
        self.running = Some(running);
        Some(start)
    }

    /// When to call [`Schedule::poll`] again, if nothing else happens.
    pub(super) fn due(&self) -> Option<Instant> {
        self.due.as_ref().map(|(_, due)| *due)
    }

    /// The reading `id` ended `now`, after `took`; `false` if it had been stopped.
    pub(super) fn finish(&mut self, id: u64, now: Instant, took: Duration) -> bool {
        let Some(running) = self.running.take_if(|running| running.id == id) else {
            self.left.retain(|&left| left != id);
            return false;
        };
        let rest = took.saturating_mul(REST).min(MAX_REST);
        self.rest = Some((running.folder.clone(), now + rest));
        true
    }

    /// The window closes: the reading that there may be ends as soon as it can.
    pub(super) fn stop(&mut self) {
        self.running = None;
    }
}

#[cfg(test)]
mod tests;
