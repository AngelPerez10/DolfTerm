//! The `dolf-procs` worker: finds which agent of `AGENTS` runs under each session's shell, from
//! a Toolhelp32 snapshot of the system taken off the UI thread.
//!
//! Requests come from session activity (output or a title change), never from a timer. They
//! are batched: at most one snapshot every [`SNAPSHOT_EVERY`] for every pane, plus a trailing one
//! when requests arrived while waiting, so an agent that starts or exits within the limit is
//! still seen. Without pending requests the thread blocks in `recv()`.
//!
//! Only image names, PIDs, parent PIDs and creation times are read; only counts are logged.

use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dolf_platform::PlatformError;
use dolf_platform::process::{
    ProcessEntry, find_in_tree, process_creation_time, snapshot_processes,
};
use dolf_ui::PaneId;
use tracing::{debug, warn};

use super::agents::agent_of_exe;
use super::lock;

/// Least time between two process snapshots.
pub(crate) const SNAPSHOT_EVERY: Duration = Duration::from_secs(2);
/// The thread's name, also the only thing its own logs carry.
const THREAD: &str = "dolf-procs";

/// What the worker found: for each pane asked about, the agent (index in `AGENTS`) that its
/// session runs, itself or under its shell, if any.
pub(crate) type Found = Vec<(PaneId, Option<usize>)>;

/// When the next snapshot is due: None without `pending` requests, else now, or
/// [`SNAPSHOT_EVERY`] after the `last_snapshot` if that is later.
fn schedule(pending: bool, last_snapshot: Option<Instant>, now: Instant) -> Option<Instant> {
    if !pending {
        return None;
    }
    Some(last_snapshot.map_or(now, |last| (last + SNAPSHOT_EVERY).max(now)))
}

/// The requests waiting for the next snapshot, shared by the requesting thread and the worker.
#[derive(Debug, Default)]
struct Batch {
    /// The latest shell PID asked about, per pane: at most one entry per pane.
    pending: HashMap<PaneId, u32>,
    last_snapshot: Option<Instant>,
}

impl Batch {
    /// Adds a request; true if the pane was not pending yet (only then is the worker nudged, so
    /// the channel holds at most one message per pane).
    fn add(&mut self, pane: PaneId, shell_pid: u32) -> bool {
        self.pending.insert(pane, shell_pid).is_none()
    }

    fn due(&self, now: Instant) -> Option<Instant> {
        schedule(!self.pending.is_empty(), self.last_snapshot, now)
    }

    /// Takes the pending requests for a snapshot taken at `now`, sorted by pane.
    fn take(&mut self, now: Instant) -> Vec<(PaneId, u32)> {
        self.last_snapshot = Some(now);
        let mut panes: Vec<(PaneId, u32)> = self.pending.drain().collect();
        panes.sort_unstable_by_key(|&(pane, _)| pane);
        panes
    }
}

/// The handle of the `dolf-procs` thread. Dropping it ends and joins the thread (bounded: at
/// most one snapshot in progress).
#[derive(Debug)]
pub(crate) struct ProcWorker {
    batch: Arc<Mutex<Batch>>,
    /// Nudges the worker when a pane becomes pending.
    tx: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl ProcWorker {
    /// Starts the worker with the real process snapshot; `deliver` runs on its thread with what
    /// each snapshot found (in the app: queue it in `Shared` and wake the UI).
    pub(crate) fn spawn(deliver: impl Fn(Found) + Send + 'static) -> io::Result<Self> {
        Self::spawn_with(scan, deliver)
    }

    /// [`ProcWorker::spawn`] with the snapshot-and-lookup step given, for the tests.
    fn spawn_with(
        mut scan: impl FnMut(&[(PaneId, u32)]) -> Found + Send + 'static,
        deliver: impl Fn(Found) + Send + 'static,
    ) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel::<()>();
        let batch = Arc::new(Mutex::new(Batch::default()));
        let shared = Arc::clone(&batch);
        let thread = thread::Builder::new().name(THREAD.into()).spawn(move || {
            loop {
                let now = Instant::now();
                let due = lock(&shared).due(now);
                let got = match due {
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(at) if at > now => rx.recv_timeout(at - now),
                    Some(_) => Err(RecvTimeoutError::Timeout),
                };
                match got {
                    // A nudge: the batch is looked at again.
                    Ok(()) => {}
                    Err(RecvTimeoutError::Timeout) => {
                        let panes = lock(&shared).take(Instant::now());
                        if panes.is_empty() {
                            continue;
                        }
                        let found = scan(&panes);
                        if !found.is_empty() {
                            deliver(found);
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        })?;
        Ok(Self {
            batch,
            tx: Some(tx),
            thread: Some(thread),
        })
    }

    /// Asks which agent runs in `shell_pid`, the program of `pane` (its shell or an agent), or
    /// under it. Answered by a later
    /// delivery, batched with the other requests. A request for a pane already pending only
    /// updates its shell PID, so the work queued is bounded by the number of panes.
    pub(crate) fn request(&self, pane: PaneId, shell_pid: u32) {
        if !lock(&self.batch).add(pane, shell_pid) {
            return;
        }
        if let Some(tx) = &self.tx {
            // Fails only if the thread ended early (its `scan` or `deliver` panicked).
            if tx.send(()).is_err() {
                warn!(thread = THREAD, "process worker gone; request dropped");
            }
        }
    }
}

impl Drop for ProcWorker {
    fn drop(&mut self) {
        drop(self.tx.take());
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            warn!(thread = THREAD, "thread panicked");
        }
    }
}

/// One system snapshot, then the agent under each shell.
fn scan(panes: &[(PaneId, u32)]) -> Found {
    scan_from(snapshot_processes(), panes)
}

/// The agent under each shell in `snapshot`. A failed snapshot (also one that could not be
/// walked to its end) delivers nothing, so the panes keep what they had; only its Win32 code is
/// logged.
fn scan_from(snapshot: Result<Vec<ProcessEntry>, PlatformError>, panes: &[(PaneId, u32)]) -> Found {
    let entries = match snapshot {
        Ok(entries) => entries,
        Err(err) => {
            warn!(error = %err, "process snapshot failed");
            return Vec::new();
        }
    };
    let found: Found = panes
        .iter()
        .map(|&(pane, pid)| {
            (
                pane,
                find_in_tree(&entries, pid, process_creation_time, agent_of_exe),
            )
        })
        .collect();
    debug!(
        processes = entries.len(),
        panes = found.len(),
        agents = found.iter().filter(|(_, a)| a.is_some()).count(),
        "process snapshot"
    );
    found
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn requests_in_one_window_share_one_snapshot() {
        let t0 = Instant::now();
        let mut b = Batch::default();
        // A first request is served at once.
        assert!(b.add(PaneId(1), 100));
        assert_eq!(b.due(t0), Some(t0));
        assert_eq!(b.take(t0), vec![(PaneId(1), 100)]);
        assert_eq!(b.due(t0), None);
        // Eight requests within the next second all wait for the same snapshot.
        for i in 0..8u32 {
            let at = t0 + ms(100 + u64::from(i) * 120);
            assert!(b.add(PaneId(u64::from(i) + 1), 100 + i));
            assert_eq!(b.due(at), Some(t0 + SNAPSHOT_EVERY));
        }
        let mut snapshots = 0;
        let mut now = t0 + ms(1000);
        while let Some(at) = b.due(now) {
            now = at;
            assert_eq!(b.take(now).len(), 8);
            snapshots += 1;
        }
        assert_eq!(snapshots, 1);
        assert_eq!(now, t0 + Duration::from_secs(2));
    }

    #[test]
    fn trailing_snapshot_catches_a_quick_exit() {
        let t = Instant::now();
        assert_eq!(schedule(false, None, t), None);
        assert_eq!(schedule(true, None, t), Some(t));
        assert_eq!(schedule(false, Some(t), t + ms(500)), None);
        // Snapshot at t, request at t+0.5 s: the next one is at t+2 s.
        assert_eq!(schedule(true, Some(t), t + ms(500)), Some(t + ms(2000)));
        assert_eq!(schedule(true, Some(t), t + ms(2500)), Some(t + ms(2500)));
        // The same pane asking again keeps only its latest shell pid.
        let mut b = Batch::default();
        assert!(b.add(PaneId(3), 7));
        b.take(t);
        assert!(b.add(PaneId(3), 7));
        assert!(!b.add(PaneId(3), 9));
        assert_eq!(b.due(t + ms(600)), Some(t + ms(2000)));
        assert_eq!(b.take(t + ms(2000)), vec![(PaneId(3), 9)]);
    }

    #[test]
    fn worker_batches_and_delivers_then_ends() {
        let (seen_tx, seen_rx) = mpsc::channel();
        let (out_tx, out_rx) = mpsc::channel();
        let w = ProcWorker::spawn_with(
            move |panes: &[(PaneId, u32)]| {
                let _ = seen_tx.send(panes.len());
                panes
                    .iter()
                    .map(|&(t, pid)| (t, (pid == 1).then_some(0)))
                    .collect()
            },
            move |found| {
                let _ = out_tx.send(found);
            },
        )
        .unwrap();
        w.request(PaneId(1), 1);
        assert_eq!(
            out_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            vec![(PaneId(1), Some(0))]
        );
        // Two requests during the throttle: one trailing snapshot for both.
        let started = Instant::now();
        w.request(PaneId(1), 1);
        w.request(PaneId(2), 2);
        let mut found = out_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        found.sort_unstable_by_key(|&(t, _)| t);
        assert_eq!(found, vec![(PaneId(1), Some(0)), (PaneId(2), None)]);
        assert!(started.elapsed() >= ms(1000));
        assert_eq!(seen_rx.try_iter().collect::<Vec<_>>(), vec![1, 2]);
        // Idle: nothing else is delivered.
        assert!(out_rx.recv_timeout(ms(300)).is_err());
        let start = Instant::now();
        drop(w);
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(matches!(out_rx.recv(), Err(mpsc::RecvError)));
    }

    #[test]
    fn a_failed_snapshot_delivers_nothing_so_tabs_keep_their_agent() {
        let failed = || {
            Err(PlatformError::Win32 {
                call: "Process32NextW",
                code: 5,
            })
        };
        assert_eq!(
            scan_from(failed(), &[(PaneId(1), 10), (PaneId(2), 11)]),
            Found::new()
        );
        // The worker does not deliver an empty result: no pane is told "no agent".
        let (tx, rx) = mpsc::channel();
        let w = ProcWorker::spawn_with(
            move |panes| scan_from(failed(), panes),
            move |found| {
                let _ = tx.send(found);
            },
        )
        .unwrap();
        w.request(PaneId(1), std::process::id());
        assert!(rx.recv_timeout(ms(500)).is_err());
    }

    #[test]
    fn real_snapshot_finds_no_agent_under_the_test_process() {
        let (tx, rx) = mpsc::channel();
        let w = ProcWorker::spawn(move |found| {
            let _ = tx.send(found);
        })
        .unwrap();
        w.request(PaneId(1), std::process::id());
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            vec![(PaneId(1), None)]
        );
    }

    #[test]
    fn repeated_requests_for_a_pending_tab_are_dropped() {
        // Only the first request of a pending pane nudges the worker; the rest update the PID.
        let mut b = Batch::default();
        assert!(b.add(PaneId(1), 10));
        for _ in 0..1000 {
            assert!(!b.add(PaneId(1), 11));
        }
        assert!(b.add(PaneId(2), 20));
        assert_eq!(b.pending.len(), 2);
        assert_eq!(
            b.take(Instant::now()),
            vec![(PaneId(1), 11), (PaneId(2), 20)]
        );
        assert!(b.add(PaneId(1), 11));

        // On the worker: a flood of requests during the throttle gives one batch, one per pane.
        let (seen_tx, seen_rx) = mpsc::channel();
        let (out_tx, out_rx) = mpsc::channel();
        let w = ProcWorker::spawn_with(
            move |panes: &[(PaneId, u32)]| {
                let _ = seen_tx.send(panes.to_vec());
                panes.iter().map(|&(t, _)| (t, None)).collect()
            },
            move |found| {
                let _ = out_tx.send(found);
            },
        )
        .unwrap();
        w.request(PaneId(1), 1);
        out_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        for i in 0..1000 {
            w.request(PaneId(1), 1 + i % 2);
            w.request(PaneId(2), 2);
        }
        assert_eq!(
            out_rx.recv_timeout(Duration::from_secs(10)).unwrap().len(),
            2
        );
        assert!(out_rx.recv_timeout(ms(500)).is_err());
        assert_eq!(
            seen_rx.try_iter().collect::<Vec<_>>(),
            vec![vec![(PaneId(1), 1)], vec![(PaneId(1), 2), (PaneId(2), 2)]]
        );
    }
}
