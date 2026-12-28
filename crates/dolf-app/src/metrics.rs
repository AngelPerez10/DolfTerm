//! The measurement contract of `dolfterm --metrics-dir <dir>` (security rule S3), read by
//! `dolf-uibench`.
//!
//! Without the flag no [`Recorder`] exists and nothing here runs (the `"DolfTerm.MetricsMark"`
//! message is then ignored). With it:
//! - `<dir>/ready` is created once a `Present` has shown output of the shell and the agent scan
//!   has been delivered to the UI (with the frame that shows it, if it needed one), so nothing
//!   started at launch can still redraw after `ready`;
//! - for each key sent to the session, the latency is the time from the event handler to the end
//!   of the first `Present` whose frame includes output that arrived after the key; a key with no
//!   output within [`KEY_TIMEOUT`] is not measured;
//! - `Present`s are counted, and those between `Marker(0)` and `Marker(1)` (the idle window) too;
//! - `Marker(n)` with `n >= 2` is a UI-latency probe: the `QueryPerformanceCounter` value at its
//!   delivery to the app is recorded (the counter is system-wide, so the tool that posted it can
//!   subtract its own reading at the post);
//! - on `CloseRequested`, `<dir>/metrics.json` is written:
//!   `{ "first_frame_ms": f64, "key_latency_ms": [f64 | null], "presents": u64,
//!   "idle_presents": u64, "marker_delivered_qpc": [[n, qpc]] }`, where `first_frame_ms` is the
//!   time from the creation of the process to the end of the first `Present`, and
//!   `key_latency_ms` has one entry per key sent, in order, `null` for a key not measured.
//!
//! Both files are created with `create_new`: an existing file (or link) is never overwritten or
//! followed. Timestamps are [`Instant`]s, which Windows takes from `QueryPerformanceCounter`.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A key with no output within this time is not measured.
pub(crate) const KEY_TIMEOUT: Duration = Duration::from_secs(1);

/// File created once the shell's first output is on screen.
pub(crate) const READY_FILE: &str = "ready";

/// File written on close.
pub(crate) const METRICS_FILE: &str = "metrics.json";

/// `Marker` value that opens the idle window.
pub(crate) const MARK_IDLE_START: u32 = 0;

/// `Marker` value that closes the idle window.
pub(crate) const MARK_IDLE_END: u32 = 1;

/// Keys waiting for output or for a present, at most (older ones are dropped first).
const MAX_PENDING_KEYS: usize = 4096;

/// Keys recorded, at most (later keys are not recorded at all).
const MAX_SAMPLES: usize = 100_000;

/// Probe deliveries recorded, at most.
const MAX_PROBES: usize = 4096;

/// Records the metrics of one `--metrics-dir` run.
// The flags are independent one-way latches, not a hidden enum.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug)]
pub(crate) struct Recorder {
    dir: PathBuf,
    /// Keys sent to the session whose output has not arrived yet, oldest first: (ordinal, time).
    waiting_output: VecDeque<(usize, Instant)>,
    /// Keys whose output arrived, waiting for the present that shows it.
    waiting_present: Vec<(usize, Instant)>,
    /// One entry per key sent, in order; `None` until (or unless) it is measured.
    latencies_ms: Vec<Option<f64>>,
    /// `(n, QPC)` for each delivered `Marker(n >= 2)`.
    probes: Vec<(u32, u64)>,
    presents: u64,
    idle_presents: u64,
    idle: bool,
    first_frame_ms: Option<f64>,
    /// The shell has produced output (shown by the next present).
    output_seen: bool,
    /// A present has shown the shell's output.
    output_presented: bool,
    /// The agent scan was delivered and needs no more frames.
    agents_done: bool,
    /// The agent scan was delivered and the next present shows it.
    agents_pending_frame: bool,
    /// `ready` was created (or its creation was attempted).
    ready_done: bool,
    /// `metrics.json` was written (or its writing was attempted).
    finished: bool,
}

impl Recorder {
    /// A recorder writing into `dir` (validated by the caller: absolute and existing).
    pub(crate) fn new(dir: PathBuf) -> Recorder {
        Recorder {
            dir,
            waiting_output: VecDeque::new(),
            waiting_present: Vec::new(),
            latencies_ms: Vec::new(),
            probes: Vec::new(),
            presents: 0,
            idle_presents: 0,
            idle: false,
            first_frame_ms: None,
            output_seen: false,
            output_presented: false,
            agents_done: false,
            agents_pending_frame: false,
            ready_done: false,
            finished: false,
        }
    }

    /// A key was sent to the session at `at`.
    pub(crate) fn on_key(&mut self, at: Instant) {
        if self.latencies_ms.len() >= MAX_SAMPLES {
            return;
        }
        let ordinal = self.latencies_ms.len();
        self.latencies_ms.push(None);
        if self.waiting_output.len() >= MAX_PENDING_KEYS {
            self.waiting_output.pop_front();
        }
        self.waiting_output.push_back((ordinal, at));
    }

    /// Output of the shell reached the frame at `at`.
    pub(crate) fn on_output(&mut self, at: Instant) {
        self.output_seen = true;
        // Every key sent before this output is answered by it, unless it waited too long.
        while let Some(key) = self.waiting_output.pop_front() {
            if at.saturating_duration_since(key.1) <= KEY_TIMEOUT
                && self.waiting_present.len() < MAX_PENDING_KEYS
            {
                self.waiting_present.push(key);
            }
        }
    }

    /// The agent scan was delivered to the UI; `redraw` if the UI asked for a frame to show it
    /// (`ready` then waits for that frame).
    ///
    /// # Errors
    /// As [`Recorder::on_present`].
    pub(crate) fn on_agents(&mut self, redraw: bool) -> io::Result<()> {
        if redraw {
            self.agents_pending_frame = true;
            return Ok(());
        }
        self.agents_done = true;
        self.try_ready()
    }

    /// A `Present` finished at `at`. `process_age` gives the time since the process was created;
    /// it is called only for the first present.
    ///
    /// # Errors
    /// Creating `ready` failed (it already exists, or the directory is not writable).
    pub(crate) fn on_present(
        &mut self,
        at: Instant,
        process_age: impl FnOnce() -> Option<Duration>,
    ) -> io::Result<()> {
        self.presents += 1;
        if self.idle {
            self.idle_presents += 1;
        }
        if self.presents == 1 {
            self.first_frame_ms = process_age().map(|age| age.as_secs_f64() * 1e3);
        }
        for (ordinal, key) in self.waiting_present.drain(..) {
            if let Some(slot) = self.latencies_ms.get_mut(ordinal) {
                *slot = Some(at.saturating_duration_since(key).as_secs_f64() * 1e3);
            }
        }
        // Keys still without output after the timeout will never be measured.
        while self
            .waiting_output
            .front()
            .is_some_and(|key| at.saturating_duration_since(key.1) > KEY_TIMEOUT)
        {
            self.waiting_output.pop_front();
        }
        self.output_presented |= self.output_seen;
        self.agents_done |= std::mem::take(&mut self.agents_pending_frame);
        self.try_ready()
    }

    /// Creates `ready` once the shell's output was presented and the agents delivered.
    fn try_ready(&mut self) -> io::Result<()> {
        if self.output_presented && self.agents_done && !self.ready_done {
            self.ready_done = true;
            create_new(&self.dir, READY_FILE, b"")?;
        }
        Ok(())
    }

    /// A `"DolfTerm.MetricsMark"` message with `mark`, delivered when the QPC read `qpc`.
    pub(crate) fn on_marker(&mut self, mark: u32, qpc: u64) {
        match mark {
            MARK_IDLE_START => self.idle = true,
            MARK_IDLE_END => self.idle = false,
            probe => {
                if self.probes.len() < MAX_PROBES {
                    self.probes.push((probe, qpc));
                }
            }
        }
    }

    /// Writes `metrics.json`; only the first call does anything.
    ///
    /// # Errors
    /// The file already exists, or the directory is not writable.
    pub(crate) fn finish(&mut self) -> io::Result<()> {
        if std::mem::replace(&mut self.finished, true) {
            return Ok(());
        }
        create_new(&self.dir, METRICS_FILE, self.to_json().as_bytes())
    }

    /// The contents of `metrics.json`.
    pub(crate) fn to_json(&self) -> String {
        // Every number is finite (durations and counts), and `Display` of an `f64` never uses an
        // exponent, so this is valid JSON without a serialiser.
        let mut out = String::from("{\"first_frame_ms\":");
        match self.first_frame_ms {
            Some(ms) => {
                let _ = write!(out, "{ms}");
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"key_latency_ms\":[");
        for (i, ms) in self.latencies_ms.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            match ms {
                Some(ms) => {
                    let _ = write!(out, "{ms}");
                }
                None => out.push_str("null"),
            }
        }
        let _ = write!(
            out,
            "],\"presents\":{},\"idle_presents\":{},\"marker_delivered_qpc\":[",
            self.presents, self.idle_presents
        );
        for (i, (n, qpc)) in self.probes.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "[{n},{qpc}]");
        }
        out.push_str("]}");
        out
    }
}

/// Creates `dir/name` with `contents`; fails if anything exists at that path.
fn create_new(dir: &Path, name: &str, contents: &[u8]) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join(name))?;
    file.write_all(contents)?;
    file.sync_all()
}

#[cfg(test)]
mod tests;
