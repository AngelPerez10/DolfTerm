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
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn recorder() -> (tempfile::TempDir, Recorder) {
        let dir = tempfile::tempdir().unwrap();
        let rec = Recorder::new(dir.path().to_path_buf());
        (dir, rec)
    }

    fn json(rec: &Recorder) -> serde_json::Value {
        serde_json::from_str(&rec.to_json()).unwrap()
    }

    fn present(rec: &mut Recorder, at: Instant) {
        rec.on_present(at, || Some(ms(150))).unwrap();
    }

    /// `key_latency_ms` as one entry per key sent, `None` for a key that was not measured.
    fn keys(rec: &Recorder) -> Vec<Option<f64>> {
        json(rec)["key_latency_ms"]
            .as_array()
            .unwrap()
            .iter()
            .map(serde_json::Value::as_f64)
            .collect()
    }

    fn close_to(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 1e-6)
    }

    #[test]
    fn latency_is_recorded_after_output_and_present() {
        let (_dir, mut rec) = recorder();
        let t0 = Instant::now();
        // A present before any key measures nothing.
        present(&mut rec, t0);
        rec.on_key(t0 + ms(10));
        // Output and a present that the key is waiting for.
        rec.on_output(t0 + ms(13));
        present(&mut rec, t0 + ms(18));
        // Later presents do not measure the same key again.
        present(&mut rec, t0 + ms(40));
        let samples = keys(&rec);
        assert_eq!(samples.len(), 1, "{samples:?}");
        assert!(close_to(samples[0], 8.0), "{samples:?}");
        assert_eq!(json(&rec)["presents"], 3);
    }

    #[test]
    fn present_without_output_after_the_key_does_not_measure_it() {
        let (_dir, mut rec) = recorder();
        let t0 = Instant::now();
        // Output that arrived before the key does not answer it.
        rec.on_output(t0);
        rec.on_key(t0 + ms(5));
        present(&mut rec, t0 + ms(8));
        // Sent but not measured yet.
        assert_eq!(keys(&rec), [None]);
        rec.on_output(t0 + ms(20));
        present(&mut rec, t0 + ms(25));
        let samples = keys(&rec);
        assert_eq!(samples.len(), 1, "{samples:?}");
        assert!(close_to(samples[0], 20.0), "{samples:?}");
    }

    #[test]
    fn key_without_output_is_dropped_after_one_second() {
        let (_dir, mut rec) = recorder();
        let t0 = Instant::now();
        rec.on_key(t0);
        rec.on_key(t0 + ms(900));
        // Output 1.2 s after the first key: too late for it, in time for the second.
        rec.on_output(t0 + ms(1200));
        present(&mut rec, t0 + ms(1210));
        // In key order; the dropped key stays as `null`, so it can be counted as missing.
        let samples = keys(&rec);
        assert_eq!(samples.len(), 2, "{samples:?}");
        assert_eq!(samples[0], None);
        assert!(close_to(samples[1], 310.0), "{samples:?}");
        // A key never answered is dropped at a present more than a second later.
        rec.on_key(t0 + ms(2000));
        present(&mut rec, t0 + ms(3500));
        rec.on_output(t0 + ms(3600));
        present(&mut rec, t0 + ms(3610));
        let samples = keys(&rec);
        assert_eq!(samples.len(), 3, "{samples:?}");
        assert_eq!(samples[2], None);
    }

    #[test]
    fn idle_presents_count_between_markers() {
        let (_dir, mut rec) = recorder();
        let t0 = Instant::now();
        present(&mut rec, t0);
        rec.on_marker(MARK_IDLE_START, 1);
        present(&mut rec, t0 + ms(1));
        present(&mut rec, t0 + ms(2));
        rec.on_marker(MARK_IDLE_END, 2);
        present(&mut rec, t0 + ms(3));
        // Probes do not open or close the idle window.
        rec.on_marker(7, 3);
        present(&mut rec, t0 + ms(4));
        let v = json(&rec);
        assert_eq!(v["presents"], 5);
        assert_eq!(v["idle_presents"], 2);
    }

    #[test]
    fn marker_probes_record_their_delivery_qpc() {
        let (_dir, mut rec) = recorder();
        rec.on_marker(MARK_IDLE_START, 10);
        rec.on_marker(2, 1_000);
        rec.on_marker(51, 2_500);
        rec.on_marker(MARK_IDLE_END, 3_000);
        let v = json(&rec);
        assert_eq!(
            v["marker_delivered_qpc"],
            serde_json::json!([[2, 1_000], [51, 2_500]]),
            "{v}"
        );
    }

    #[test]
    fn metrics_json_has_expected_fields() {
        let (dir, mut rec) = recorder();
        let t0 = Instant::now();
        rec.on_present(t0, || Some(Duration::from_micros(123_500)))
            .unwrap();
        rec.finish().unwrap();
        let text = std::fs::read_to_string(dir.path().join(METRICS_FILE)).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let obj = v.as_object().unwrap();
        let mut keys: Vec<_> = obj.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "first_frame_ms",
                "idle_presents",
                "key_latency_ms",
                "marker_delivered_qpc",
                "presents"
            ]
        );
        assert!((v["first_frame_ms"].as_f64().unwrap() - 123.5).abs() < 1e-6);
        assert_eq!(v["key_latency_ms"].as_array().unwrap().len(), 0);
        assert_eq!(v["presents"].as_u64(), Some(1));
        assert_eq!(v["idle_presents"].as_u64(), Some(0));
        assert_eq!(v["marker_delivered_qpc"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn ready_is_created_when_shell_output_is_presented() {
        let (dir, mut rec) = recorder();
        let ready = dir.path().join(READY_FILE);
        let t0 = Instant::now();
        rec.on_agents(false).unwrap();
        present(&mut rec, t0);
        assert!(!ready.exists(), "ready before any shell output");
        rec.on_output(t0 + ms(5));
        assert!(!ready.exists(), "ready before the output was presented");
        present(&mut rec, t0 + ms(9));
        assert!(ready.is_file());
        // Later presents do not try again.
        present(&mut rec, t0 + ms(20));
    }

    #[test]
    fn ready_waits_for_the_agents_and_their_frame() {
        let (dir, mut rec) = recorder();
        let ready = dir.path().join(READY_FILE);
        let t0 = Instant::now();
        rec.on_output(t0);
        present(&mut rec, t0 + ms(1));
        assert!(!ready.exists(), "ready before the agents were delivered");
        // Delivered with a redraw: ready comes with the frame that shows them.
        rec.on_agents(true).unwrap();
        assert!(!ready.exists(), "ready before the agents' frame");
        present(&mut rec, t0 + ms(2));
        assert!(ready.is_file());

        // Delivered without a redraw, after the output was presented: ready at once.
        let (dir, mut rec) = recorder();
        rec.on_output(t0);
        present(&mut rec, t0 + ms(1));
        rec.on_agents(false).unwrap();
        assert!(dir.path().join(READY_FILE).is_file());

        // Delivered before any output: ready still waits for the output's present.
        let (dir, mut rec) = recorder();
        rec.on_agents(false).unwrap();
        present(&mut rec, t0);
        assert!(!dir.path().join(READY_FILE).exists());
        rec.on_output(t0 + ms(1));
        present(&mut rec, t0 + ms(2));
        assert!(dir.path().join(READY_FILE).is_file());
    }

    #[test]
    fn metrics_files_are_never_overwritten() {
        let (dir, mut rec) = recorder();
        let ready = dir.path().join(READY_FILE);
        let metrics = dir.path().join(METRICS_FILE);
        std::fs::write(&ready, "old ready").unwrap();
        std::fs::write(&metrics, "old metrics").unwrap();
        let t0 = Instant::now();
        rec.on_output(t0);
        rec.on_agents(false).unwrap();
        assert!(rec.on_present(t0 + ms(1), || Some(ms(1))).is_err());
        assert!(rec.finish().is_err());
        assert_eq!(std::fs::read_to_string(&ready).unwrap(), "old ready");
        assert_eq!(std::fs::read_to_string(&metrics).unwrap(), "old metrics");
        // A second close attempt does nothing more.
        assert!(rec.finish().is_ok());
    }

    #[test]
    fn unknown_first_frame_is_null() {
        let (_dir, mut rec) = recorder();
        rec.on_present(Instant::now(), || None).unwrap();
        assert!(json(&rec)["first_frame_ms"].is_null());
    }
}
