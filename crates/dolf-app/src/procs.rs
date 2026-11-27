//! The `dolf-procs` worker: finds which agent of `AGENTS` runs under each session's shell, from
//! a Toolhelp32 snapshot of the system taken off the UI thread.
//!
//! Requests come from session activity (output or a title change), never from a timer. They
//! are batched: at most one snapshot every [`SNAPSHOT_EVERY`] for every tab, plus a trailing one
//! when requests arrived while waiting, so an agent that starts or exits within the limit is
//! still seen. Without pending requests the thread blocks in `recv()`.
//!
//! Only image names, PIDs, parent PIDs and creation times are read; only counts are logged.
// Wired into the app by the next step (Task 5); until then only the tests use it.
#![cfg_attr(not(test), allow(dead_code))]

use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dolf_platform::process::{find_descendant, process_creation_time, snapshot_processes};
use tracing::{debug, warn};

use super::agents::agent_of_exe;
use super::tabs::TabId;

/// Least time between two process snapshots.
pub(crate) const SNAPSHOT_EVERY: Duration = Duration::from_secs(2);

/// What the worker found: for each tab asked about, the agent (index in `AGENTS`) under its
/// shell, if any.
pub(crate) type Found = Vec<(TabId, Option<usize>)>;

/// When the next snapshot is due: None without `pending` requests, else now, or
/// [`SNAPSHOT_EVERY`] after the `last_snapshot` if that is later.
fn schedule(pending: bool, last_snapshot: Option<Instant>, now: Instant) -> Option<Instant> {
    if !pending {
        return None;
    }
    Some(last_snapshot.map_or(now, |last| (last + SNAPSHOT_EVERY).max(now)))
}

/// The requests waiting for the next snapshot.
#[derive(Debug, Default)]
struct Batch {
    /// The latest shell PID asked about, per tab.
    pending: HashMap<TabId, u32>,
    last_snapshot: Option<Instant>,
}

impl Batch {
    fn add(&mut self, tab: TabId, shell_pid: u32, _at: Instant) {
        self.pending.insert(tab, shell_pid);
    }

    fn due(&self, now: Instant) -> Option<Instant> {
        schedule(!self.pending.is_empty(), self.last_snapshot, now)
    }

    /// Takes the pending requests for a snapshot taken at `now`, sorted by tab.
    fn take(&mut self, now: Instant) -> Vec<(TabId, u32)> {
        self.last_snapshot = Some(now);
        let mut tabs: Vec<(TabId, u32)> = self.pending.drain().collect();
        tabs.sort_unstable_by_key(|&(tab, _)| tab);
        tabs
    }
}

/// One request to the worker.
#[derive(Debug)]
struct Request {
    tab: TabId,
    shell_pid: u32,
    at: Instant,
}

/// The handle of the `dolf-procs` thread. Dropping it ends and joins the thread (bounded: at
/// most one snapshot in progress).
#[derive(Debug)]
pub(crate) struct ProcWorker {
    tx: Option<Sender<Request>>,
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
        mut scan: impl FnMut(&[(TabId, u32)]) -> Found + Send + 'static,
        deliver: impl Fn(Found) + Send + 'static,
    ) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel::<Request>();
        let thread = thread::Builder::new()
            .name("dolf-procs".into())
            .spawn(move || {
                let mut batch = Batch::default();
                loop {
                    let now = Instant::now();
                    let got = match batch.due(now) {
                        None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                        Some(at) if at > now => rx.recv_timeout(at - now),
                        Some(_) => Err(RecvTimeoutError::Timeout),
                    };
                    match got {
                        Ok(r) => batch.add(r.tab, r.shell_pid, r.at),
                        Err(RecvTimeoutError::Timeout) => {
                            let tabs = batch.take(Instant::now());
                            let found = scan(&tabs);
                            if !found.is_empty() {
                                deliver(found);
                            }
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            })?;
        Ok(Self {
            tx: Some(tx),
            thread: Some(thread),
        })
    }

    /// Asks which agent runs under `shell_pid`, the shell of `tab`. Answered by a later
    /// delivery, batched with the other requests.
    pub(crate) fn request(&self, tab: TabId, shell_pid: u32, now: Instant) {
        if let Some(tx) = &self.tx {
            // The thread only ends when `tx` is dropped, so the send cannot fail before.
            let _ = tx.send(Request {
                tab,
                shell_pid,
                at: now,
            });
        }
    }
}

impl Drop for ProcWorker {
    fn drop(&mut self) {
        drop(self.tx.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// One system snapshot, then the agent under each shell. A failed snapshot delivers nothing
/// (the tabs keep what they had); only its Win32 code is logged.
fn scan(tabs: &[(TabId, u32)]) -> Found {
    let entries = match snapshot_processes() {
        Ok(entries) => entries,
        Err(err) => {
            warn!(error = %err, "process snapshot failed");
            return Vec::new();
        }
    };
    let found: Found = tabs
        .iter()
        .map(|&(tab, pid)| {
            (
                tab,
                find_descendant(&entries, pid, process_creation_time, agent_of_exe),
            )
        })
        .collect();
    debug!(
        processes = entries.len(),
        tabs = found.len(),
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
        b.add(TabId(1), 100, t0);
        assert_eq!(b.due(t0), Some(t0));
        assert_eq!(b.take(t0), vec![(TabId(1), 100)]);
        assert_eq!(b.due(t0), None);
        // Eight requests within the next second all wait for the same snapshot.
        for i in 0..8u32 {
            let at = t0 + ms(100 + u64::from(i) * 120);
            b.add(TabId(u64::from(i) + 1), 100 + i, at);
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
        // The same tab asking again keeps only its latest shell pid.
        let mut b = Batch::default();
        b.add(TabId(3), 7, t);
        b.take(t);
        b.add(TabId(3), 7, t + ms(500));
        b.add(TabId(3), 9, t + ms(600));
        assert_eq!(b.due(t + ms(600)), Some(t + ms(2000)));
        assert_eq!(b.take(t + ms(2000)), vec![(TabId(3), 9)]);
    }

    #[test]
    fn worker_batches_and_delivers_then_ends() {
        let (seen_tx, seen_rx) = mpsc::channel();
        let (out_tx, out_rx) = mpsc::channel();
        let w = ProcWorker::spawn_with(
            move |tabs: &[(TabId, u32)]| {
                let _ = seen_tx.send(tabs.len());
                tabs.iter()
                    .map(|&(t, pid)| (t, (pid == 1).then_some(0)))
                    .collect()
            },
            move |found| {
                let _ = out_tx.send(found);
            },
        )
        .unwrap();
        w.request(TabId(1), 1, Instant::now());
        assert_eq!(
            out_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            vec![(TabId(1), Some(0))]
        );
        // Two requests during the throttle: one trailing snapshot for both.
        let started = Instant::now();
        w.request(TabId(1), 1, Instant::now());
        w.request(TabId(2), 2, Instant::now());
        let mut found = out_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        found.sort_unstable_by_key(|&(t, _)| t);
        assert_eq!(found, vec![(TabId(1), Some(0)), (TabId(2), None)]);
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
    fn real_snapshot_finds_no_agent_under_the_test_process() {
        let (tx, rx) = mpsc::channel();
        let w = ProcWorker::spawn(move |found| {
            let _ = tx.send(found);
        })
        .unwrap();
        w.request(TabId(1), std::process::id(), Instant::now());
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            vec![(TabId(1), None)]
        );
    }
}
