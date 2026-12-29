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
/// A reading ends by itself in 2 s ([`dolf_project::Limits`]). One that goes on for this long waits
/// for a disk that does not answer, and the other folders do not wait for it.
const PATIENCE: Duration = Duration::from_secs(4);
/// How many readings may go on after being stopped. They end soon, unless the disk does not
/// answer: with so many held there, no other starts.
const MAX_LEFT: usize = 3;

/// The reading that goes on. Dropped, it is stopped: nobody waits for it any more.
struct Running {
    id: u64,
    folder: PathBuf,
    /// When it has gone on for too long.
    late: Instant,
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
    /// Another folder waits for the reading that goes on.
    others: bool,
    /// The readings that were stopped and have not ended. Their folders are not read again until
    /// they do.
    left: Vec<(u64, PathBuf)>,
    last_id: u64,
    /// When each folder that is to be read may be.
    due: Vec<(PathBuf, Instant)>,
    /// The folders read lately, and until when they rest.
    rest: Vec<(PathBuf, Instant)>,
}

impl Schedule {
    /// Stops the reading of a folder that is not `seen` any more, or that is late `now`, if there is
    /// one and another folder is `wanted`. Returns that folder: what it would have said is still
    /// unknown.
    pub(super) fn leave(
        &mut self,
        seen: &[&Path],
        wanted: &[&Path],
        now: Instant,
    ) -> Option<PathBuf> {
        let gone = |running: &mut Running| {
            let folder = running.folder.as_path();
            let others = wanted.iter().any(|&other| other != folder);
            others && (now >= running.late || !seen.contains(&folder))
        };
        let running = self.running.take_if(gone)?;
        self.left.push((running.id, running.folder.clone()));
        Some(running.folder.clone())
    }

    fn is_busy(&self) -> bool {
        self.running.is_some() || self.left.len() >= MAX_LEFT
    }

    /// `wanted` are the folders whose projects have to be read, what matters most first. Returns
    /// the reading to start `now`, if there is one; else [`Schedule::due`] says when to ask again.
    pub(super) fn poll(&mut self, wanted: &[&Path], now: Instant) -> Option<Start> {
        let free = |folder: &&Path| !self.left.iter().any(|(_, left)| left == folder);
        let wanted: Vec<&Path> = wanted.iter().copied().filter(free).collect();
        let reading = self
            .running
            .as_ref()
            .map(|running| running.folder.as_path());
        self.others = reading.is_some_and(|of| wanted.iter().any(|&folder| folder != of));
        self.rest.retain(|(_, until)| *until > now);
        self.due
            .retain(|(folder, _)| wanted.contains(&folder.as_path()));
        if self.is_busy() {
            // The end of a reading asks again.
            return None;
        }
        // What changes later in the same folder does not put it off: a program that goes on would
        // do it for ever.
        for &folder in &wanted {
            if when(&self.due, folder).is_none() {
                let calm = now + CALM;
                let rest = when(&self.rest, folder);
                let due = rest.map_or(calm, |until| calm.max(until));
                self.due.push((folder.to_path_buf(), due));
            }
        }
        let is_due = |folder: &&&Path| when(&self.due, folder).is_some_and(|due| due <= now);
        let folder = wanted.iter().find(is_due)?.to_path_buf();
        self.due.retain(|(of, _)| *of != folder);
        self.last_id += 1;
        let running = Running {
            id: self.last_id,
            folder,
            late: now + PATIENCE,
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
        if let Some(running) = &self.running {
            return self.others.then_some(running.late);
        }
        let due = self.due.iter().map(|(_, due)| *due);
        due.min().filter(|_| !self.is_busy())
    }

    /// The reading `id` ended `now`, after `took`; `false` if it had been stopped.
    pub(super) fn finish(&mut self, id: u64, now: Instant, took: Duration) -> bool {
        let Some(running) = self.running.take_if(|running| running.id == id) else {
            self.left.retain(|(left, _)| *left != id);
            return false;
        };
        let rest = took.saturating_mul(REST).min(MAX_REST);
        self.rest.retain(|(folder, _)| *folder != running.folder);
        self.rest.push((running.folder.clone(), now + rest));
        true
    }

    /// The window closes: the reading that there may be ends as soon as it can.
    pub(super) fn stop(&mut self) {
        self.running = None;
    }
}

/// The time of `folder` in `times`.
fn when(times: &[(PathBuf, Instant)], folder: &Path) -> Option<Instant> {
    let of = times.iter().find(|(of, _)| of == folder);
    of.map(|(_, at)| *at)
}

#[cfg(test)]
mod tests;
