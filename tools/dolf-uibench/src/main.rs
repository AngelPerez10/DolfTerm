//! `dolf-uibench`: measures the GUI budgets of `dolfterm.exe` and prints one flat JSON object of
//! metrics on stdout (diagnostics go to stderr), like `dolf-bench`. Consumed by `cargo xtask bench`.
//!
//! It launches the release `dolfterm.exe` (next to this executable, or `--exe <path>`) with a
//! temporary `--config` (Command Prompt), `--metrics-dir` and `--log-dir`, so neither the user's
//! configuration nor their logs are touched. Input reaches the app only through `dolf-uiprobe`,
//! which posts to the window of the launched process after checking that it owns it; no other
//! window is ever touched and no global input is injected. Memory and CPU are those of the
//! `dolfterm.exe` process alone (the shell and the console host are separate processes).
//!
//! First frame: one discarded warm-up launch (reported as `gui_first_launch_after_build_ms`, no
//! bound), then the median `first_frame_ms` of three launches, the last of which also runs the
//! scenarios:
//! 1. idle: 5 s after `ready` (which the app creates only once the shell's output is on screen
//!    and the agent scan has been delivered and drawn, so it cannot redraw the sidebar inside
//!    the window), `Marker(0)`, private bytes and CPU, 10 s, again, `Marker(1)`;
//! 2. typing: 200 `x` posted 40 ms apart, then Escape;
//! 3. flood: `type "<8 MiB file>"` once to fill the 10k-line scrollback, settle, baseline; then
//!    again, and while it floods, 50 UI-latency probes 40 ms apart: `"DolfTerm.MetricsMark"` with
//!    wParam 2..=51, timed from the post (`QueryPerformanceCounter` here) to the delivery to the
//!    app (the same system-wide counter, read by the app); growth is the peak of private bytes
//!    during the second flood minus the baseline;
//! 0. second tab (own launch): a left click posted on the `+` button, after the `WM_SETFOCUS`
//!    of a real activation (the app ignores chrome clicks without the focus, S20; the release
//!    build has no test-command hook, and modifiers are read with `GetKeyState`, so a shortcut
//!    cannot be posted), opens the New session view (spec E9); a posted Enter there is Open
//!    terminal (E8), which turns the view into a terminal tab. A `--metrics-dir` run has no
//!    `state.toml` (S21), so Open terminal saves nothing and the user's file is never touched.
//!    The metric is private bytes with two terminal tabs minus with one, read a fixed settle time
//!    after the new shell appears. Then the Agent usage icon is clicked the same way and the
//!    private bytes the (empty) view adds are reported, without a budget;
//! 4. close (`WM_CLOSE`), exit within 6 s, then `metrics.json` is read.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use dolf_platform::metrics::{process_metrics, qpc_frequency, qpc_ticks};
use dolf_platform::{ProcessMetrics, harden_process, os};
use dolf_uiprobe as ui_probe;

const EXIT_FAILURE: u8 = 1;
const EXIT_USAGE: u8 = 2;
const EXIT_UNSUPPORTED_OS: u8 = 3;
const USAGE: &str = "usage: dolf-uibench [--exe <dolfterm.exe>]";

const MARK: &str = "DolfTerm.MetricsMark";
const MARK_IDLE_START: usize = 0;
const MARK_IDLE_END: usize = 1;
const VK_ESCAPE: u16 = 0x1B;
const VK_RETURN: u16 = 0x0D;
const MIB: f64 = 1_048_576.0;

const READY_TIMEOUT: Duration = Duration::from_secs(30);
const IDLE_SETTLE: Duration = Duration::from_secs(5);
const IDLE_WINDOW: Duration = Duration::from_secs(10);
const KEY_GAP: Duration = Duration::from_millis(40);
const TYPED_KEYS: usize = 200;
/// UI-latency probes posted during the second flood, with marker values from [`FIRST_PROBE`].
const FLOOD_PROBES: usize = 50;
const FIRST_PROBE: usize = 2;
const FLOOD_BYTES: usize = 8 << 20;
/// `dolf_config`'s default `scrollback_lines`, kept by the bench's configuration.
const SCROLLBACK_LINES: usize = 10_000;
/// Launches whose `first_frame_ms` is measured (the median is reported), after one discarded
/// warm-up launch: the first launch after a fresh link is dominated by the antivirus scan of the
/// new binary and a cold disk cache.
const FIRST_FRAME_LAUNCHES: usize = 3;
/// Time for the last keys of a phase to be echoed and presented.
const SETTLE: Duration = Duration::from_millis(1500);
/// The flood counts as started once the app burns this much CPU in [`SAMPLE`].
const FLOOD_BUSY_CPU: Duration = Duration::from_millis(10);
/// The flood counts as over after [`FLOOD_QUIET`] with less CPU than this per [`SAMPLE`].
const FLOOD_IDLE_CPU: Duration = Duration::from_millis(3);
const FLOOD_QUIET: Duration = Duration::from_secs(1);
const FLOOD_START_TIMEOUT: Duration = Duration::from_secs(10);
const FLOOD_TIMEOUT: Duration = Duration::from_secs(180);
const SAMPLE: Duration = Duration::from_millis(100);
const EXIT_TIMEOUT: Duration = Duration::from_secs(6);
const SECOND_TAB_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a view tab may take to show its title.
const VIEW_TIMEOUT: Duration = Duration::from_secs(5);
/// Window titles of the view tabs (the label before the `" — DolfTerm"` suffix).
const NEW_SESSION_TITLE: &str = "New session";
const USAGE_TITLE: &str = "Agent usage";
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const MK_LBUTTON: usize = 0x0001;

/// Metric name to value, serialised as a flat JSON object.
type Report = BTreeMap<String, f64>;

/// Nearest-rank 95th percentile; `None` for no samples.
fn p95(samples: &[f64]) -> Option<f64> {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = (sorted.len() * 95).div_ceil(100).checked_sub(1)?;
    sorted.get(rank).copied()
}

/// Median (mean of the two middle values for an even count); `None` for no samples.
fn median(samples: &[f64]) -> Option<f64> {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(sorted[n / 2]),
        _ => Some(f64::midpoint(sorted[n / 2 - 1], sorted[n / 2])),
    }
}

/// Typing-phase p95 and the number of keys not measured. `latencies` holds one entry per key
/// sent, in order (`None`: no output within 1 s); the first `typed` are the typing phase.
///
/// # Errors
/// The app recorded a different number of keys than `expected` were posted.
fn key_summary(latencies: &[Option<f64>], typed: usize, expected: usize) -> Result<(f64, usize)> {
    ensure!(
        latencies.len() == expected,
        "dolfterm recorded {} keys, but {expected} were posted",
        latencies.len()
    );
    let missing = latencies.iter().filter(|l| l.is_none()).count();
    let measured: Vec<f64> = latencies[..typed.min(expected)]
        .iter()
        .flatten()
        .copied()
        .collect();
    let p95 = p95(&measured).context("no typing key was measured")?;
    Ok((p95, missing))
}

/// Latencies in ms of the probes `posted` (value, QPC at the post), paired by value with their
/// first delivery in `delivered`, and the number of probes never delivered.
fn probe_latencies(
    posted: &[(u32, u64)],
    delivered: &[(u32, u64)],
    freq: u64,
) -> (Vec<f64>, usize) {
    #[allow(clippy::cast_precision_loss)] // tick differences far below 2^52
    let to_ms = |ticks: u64| ticks as f64 * 1e3 / freq.max(1) as f64;
    let mut latencies = Vec::with_capacity(posted.len());
    let mut missing = 0;
    for &(n, at) in posted {
        match delivered.iter().find(|(m, _)| *m == n) {
            Some(&(_, got)) => latencies.push(to_ms(got.saturating_sub(at))),
            None => missing += 1,
        }
    }
    (latencies, missing)
}

/// The window of the launched app. Every post goes through `dolf-uiprobe`, which refuses (and
/// sends nothing) unless the window belongs to `pid`.
#[derive(Debug, Clone, Copy)]
struct Target {
    hwnd: isize,
    pid: u32,
}

impl Target {
    fn char(self, ch: char) -> Result<()> {
        Ok(ui_probe::post_char(self.hwnd, self.pid, ch)?)
    }

    fn key(self, vk: u16) -> Result<()> {
        Ok(ui_probe::post_key(self.hwnd, self.pid, vk)?)
    }

    fn mark(self, mark: usize) -> Result<()> {
        Ok(ui_probe::post_registered(self.hwnd, self.pid, MARK, mark)?)
    }

    fn close(self) -> Result<()> {
        Ok(ui_probe::post_close(self.hwnd, self.pid)?)
    }

    /// A left click at the client pixel `(x, y)` on the chrome, preceded by the `WM_SETFOCUS` a
    /// real activation delivers (the post does not take the system focus).
    fn chrome_click(self, (x, y): (i32, i32)) -> Result<()> {
        ui_probe::post_focus(self.hwnd, self.pid)?;
        ui_probe::post_mouse(self.hwnd, self.pid, WM_LBUTTONDOWN, MK_LBUTTON, x, y)?;
        ui_probe::post_mouse(self.hwnd, self.pid, WM_LBUTTONUP, 0, x, y)?;
        Ok(())
    }

    fn text(self, text: &str) -> Result<()> {
        text.chars().try_for_each(|ch| self.char(ch))
    }
}

/// The launched `dolfterm.exe`, killed on drop if it is still running.
#[derive(Debug)]
struct App {
    child: Child,
    pid: u32,
}

impl App {
    fn metrics(&self) -> Result<ProcessMetrics> {
        process_metrics(self.pid).context("cannot read the metrics of dolfterm.exe")
    }

    fn private_mib(&self) -> Result<f64> {
        Ok(mib(self.metrics()?.private_bytes))
    }

    /// Waits up to `timeout` for the process to end.
    fn wait_exit(&mut self, timeout: Duration) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            if self.child.try_wait()?.is_some() {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[allow(clippy::cast_precision_loss)] // sizes far below 2^52
fn mib(bytes: u64) -> f64 {
    bytes as f64 / MIB
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// Security rule S6: the paths of the work directory end up in a `cmd` command line, so they
/// may only contain characters that `cmd` gives no meaning to (no spaces, quotes, `%`, `^`,
/// `&`, ...).
fn is_plain_path(path: &Path) -> bool {
    path.to_str().is_some_and(|p| {
        p.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '\\' | ':' | '.' | '_' | '-'))
    })
}

/// A new work directory under the system temporary directory, without spaces (S6).
fn work_dir() -> Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new()
        .prefix("dolf-uibench-")
        .tempdir()
        .context("cannot create the work directory")?;
    ensure!(
        is_plain_path(dir.path()),
        "the temporary directory path contains characters unsafe in a cmd command line"
    );
    Ok(dir)
}

/// Writes `bytes` of printable ASCII lines (CRLF) to `path`; returns the number of lines.
fn write_flood_file(path: &Path, bytes: usize) -> Result<usize> {
    let mut out = BufWriter::new(std::fs::File::create(path)?);
    let mut written = 0;
    let mut line_no = 0u64;
    while written < bytes {
        let line = format!(
            "dolf-uibench flood line {line_no:08} abcdefghijklmnopqrstuvwxyz ABCDEFGHIJKLMNOPQRSTUVWXYZ 0123456789\r\n"
        );
        let take = line.len().min(bytes - written);
        out.write_all(&line.as_bytes()[..take])?;
        written += take;
        line_no += 1;
    }
    out.flush()?;
    Ok(usize::try_from(line_no)?)
}

/// Waits up to `timeout` for `path` to exist.
fn wait_file(path: &Path, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while !path.exists() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

/// The `dolfterm.exe` next to this executable (both are in `target/release`).
fn default_exe() -> Result<PathBuf> {
    let me = std::env::current_exe().context("cannot locate dolf-uibench.exe")?;
    Ok(me.with_file_name("dolfterm.exe"))
}

/// Writes the bench configuration (Command Prompt, default scrollback, starting in `work`).
fn write_config(work: &Path) -> Result<PathBuf> {
    let config = work.join("config.toml");
    let start = work.to_str().context("non-Unicode work directory")?;
    std::fs::write(
        &config,
        format!("default_shell = \"Command Prompt\"\nstarting_directory = '{start}'\n"),
    )?;
    Ok(config)
}

/// A launched app whose window exists and whose shell output is on screen.
#[derive(Debug)]
struct Running {
    app: App,
    target: Target,
    metrics_dir: PathBuf,
}

impl Running {
    /// Closes the window, waits for the exit and reads `metrics.json`.
    fn close(mut self) -> Result<AppMetrics> {
        self.target.close()?;
        ensure!(
            self.app.wait_exit(EXIT_TIMEOUT)?,
            "dolfterm did not exit within {EXIT_TIMEOUT:?} of WM_CLOSE"
        );
        read_metrics(&self.metrics_dir.join("metrics.json"))
    }
}

/// Launches the app with its own `metrics` and `logs` directories under `work/<name>` and waits
/// for `ready`.
fn start(exe: &Path, work: &Path, config: &Path, name: &str) -> Result<Running> {
    let run_dir = work.join(name);
    std::fs::create_dir(&run_dir)?;
    let (app, metrics_dir) = launch(exe, work, &run_dir, config)?;
    let hwnd = ui_probe::find_window_of_process(app.pid, READY_TIMEOUT)
        .context("dolfterm showed no window")?;
    let target = Target { hwnd, pid: app.pid };
    ensure!(
        wait_file(&metrics_dir.join("ready"), READY_TIMEOUT),
        "dolfterm did not show the shell's output within {READY_TIMEOUT:?}"
    );
    Ok(Running {
        app,
        target,
        metrics_dir,
    })
}

/// `first_frame_ms` of one launch that does nothing but start and close.
fn first_frame(exe: &Path, work: &Path, config: &Path, name: &str) -> Result<f64> {
    Ok(start(exe, work, config, name)?.close()?.first_frame_ms)
}

fn launch(exe: &Path, work: &Path, run_dir: &Path, config: &Path) -> Result<(App, PathBuf)> {
    let metrics_dir = run_dir.join("metrics");
    let logs = run_dir.join("logs");
    std::fs::create_dir(&metrics_dir)?;
    std::fs::create_dir(&logs)?;
    let child = Command::new(exe)
        .arg("--config")
        .arg(config)
        .arg("--metrics-dir")
        .arg(&metrics_dir)
        .arg("--log-dir")
        .arg(&logs)
        .current_dir(work)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("cannot launch {}", exe.display()))?;
    let pid = child.id();
    Ok((App { child, pid }, metrics_dir))
}

/// Idle scenario: private MiB at the end of the window and CPU ms used during it.
fn idle(app: &App, target: Target) -> Result<(f64, f64)> {
    thread::sleep(IDLE_SETTLE);
    target.mark(MARK_IDLE_START)?;
    let before = app.metrics()?;
    thread::sleep(IDLE_WINDOW);
    let after = app.metrics()?;
    target.mark(MARK_IDLE_END)?;
    let cpu = after.cpu_time.saturating_sub(before.cpu_time);
    Ok((mib(after.private_bytes), ms(cpu)))
}

/// Number of `cmd.exe` children of the app.
fn cmd_children(pid: u32) -> Result<usize> {
    Ok(ui_probe::child_processes(pid)?
        .iter()
        .filter(|c| c.exe.eq_ignore_ascii_case("cmd.exe"))
        .count())
}

/// The chrome buttons the bench clicks.
#[derive(Debug, Clone, Copy)]
enum Button {
    /// `+`, which opens New session (spec E9).
    NewTab,
    /// The Agent usage icon, the first of the title bar's right icons.
    Usage,
}

/// The centre, in client pixels, of `button` with `tabs` tabs and the sidebar open.
fn chrome_centre(target: Target, tabs: usize, button: Button) -> Result<(i32, i32)> {
    let dpi = ui_probe::window_dpi(target.hwnd);
    #[allow(clippy::cast_precision_loss)] // window sizes far below 2^24
    let scale = dpi as f32 / 96.0;
    let (w, h) = ui_probe::client_size(target.hwnd, target.pid)?;
    #[allow(clippy::cast_precision_loss)]
    let client_dip = (w as f32 / scale, h as f32 / scale);
    let layout = dolf_ui::chrome::ChromeLayout::compute(client_dip, tabs, true);
    let r = match button {
        Button::NewTab => layout.new_tab,
        Button::Usage => layout.right_icons[0],
    };
    #[allow(clippy::cast_possible_truncation)] // pixel coordinates
    let px = |v: f32| (v * scale).round() as i32;
    Ok((px(r.x + r.w / 2.0), px(r.y + r.h / 2.0)))
}

/// Waits up to [`VIEW_TIMEOUT`] for the window title to start with `label`.
fn wait_title(target: Target, label: &str) -> Result<()> {
    let deadline = Instant::now() + VIEW_TIMEOUT;
    while !ui_probe::window_text(target.hwnd).starts_with(label) {
        ensure!(
            Instant::now() < deadline,
            "the {label} view did not open within {VIEW_TIMEOUT:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Private MiB added by a second terminal tab, and then by the Agent usage view. The second tab
/// is opened as a user does since spec E9: a click on `+` opens New session, and Enter there is
/// Open terminal. It waits for the shell and then a fixed [`IDLE_SETTLE`] (it does not check
/// that the app is idle), and subtracts the private MiB with one tab. Run on a quiet app.
fn second_tab(app: &App, target: Target) -> Result<(f64, f64)> {
    thread::sleep(SETTLE);
    let one = app.private_mib()?;
    let before = cmd_children(app.pid)?;
    target.chrome_click(chrome_centre(target, 1, Button::NewTab)?)?;
    wait_title(target, NEW_SESSION_TITLE)?;
    // Enter acts only with the focus (S20), as a real key does.
    ui_probe::post_focus(target.hwnd, target.pid)?;
    target.key(VK_RETURN)?;
    let deadline = Instant::now() + SECOND_TAB_TIMEOUT;
    while cmd_children(app.pid)? <= before {
        ensure!(
            Instant::now() < deadline,
            "the second tab's shell did not start within {SECOND_TAB_TIMEOUT:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
    // Let the shell's first output arrive and the frames settle.
    thread::sleep(IDLE_SETTLE);
    let two = app.private_mib()?;
    target.chrome_click(chrome_centre(target, 2, Button::Usage)?)?;
    wait_title(target, USAGE_TITLE)?;
    thread::sleep(SETTLE);
    let usage = app.private_mib()?;
    eprintln!(
        "dolf-uibench: one tab {one:.1} MiB, two tabs {two:.1} MiB, with Agent usage {usage:.1} MiB"
    );
    Ok((two - one, usage - two))
}

fn typing(target: Target) -> Result<()> {
    for _ in 0..TYPED_KEYS {
        target.char('x')?;
        thread::sleep(KEY_GAP);
    }
    target.key(VK_ESCAPE)?;
    thread::sleep(SETTLE);
    Ok(())
}

/// The flood's measurements.
#[derive(Debug)]
struct Flood {
    growth_mib: f64,
    peak_mib: f64,
    duration_ms: f64,
    /// Characters of the `type` command lines (each one is a measured key too).
    command_keys: usize,
    /// `(marker value, QPC at the post)` of each probe.
    probes: Vec<(u32, u64)>,
}

/// CPU used by the app during the next [`SAMPLE`], and the peak private MiB seen.
fn sample(app: &App, peak: &mut f64) -> Result<Duration> {
    let before = app.metrics()?;
    thread::sleep(SAMPLE);
    let after = app.metrics()?;
    *peak = peak.max(mib(before.private_bytes).max(mib(after.private_bytes)));
    Ok(after.cpu_time.saturating_sub(before.cpu_time))
}

/// The flood scenario. A first flood (≥ [`SCROLLBACK_LINES`] lines) fills the scrollback, whose
/// memory is designed and bounded by `scrollback_10k_120_mib`; once the output settles the
/// baseline is taken, and the second flood, with [`FLOOD_PROBES`] probes posted during it,
/// measures the growth beyond that.
fn flood(app: &App, target: Target, file: &Path) -> Result<Flood> {
    let saturate = flood_once(app, target, file, 0)?;
    thread::sleep(SETTLE);
    let baseline = app.private_mib()?;
    let measured = flood_once(app, target, file, FLOOD_PROBES)?;
    eprintln!(
        "dolf-uibench: saturating flood {:.0} ms (peak {:.1} MiB), baseline {baseline:.1} MiB",
        saturate.duration_ms, saturate.peak_mib
    );
    Ok(Flood {
        growth_mib: (measured.peak_mib - baseline).max(0.0),
        peak_mib: measured.peak_mib,
        duration_ms: measured.duration_ms,
        command_keys: saturate.command_keys + measured.command_keys,
        probes: measured.probes,
    })
}

/// Types `type "<file>"`, then posts `probes` UI-latency probes while it floods, and waits for the
/// output to settle. `growth_mib` is left at 0; `peak_mib` is the peak during this flood.
fn flood_once(app: &App, target: Target, file: &Path, probes: usize) -> Result<Flood> {
    let mut peak = app.private_mib()?;
    // S6: a path without spaces or cmd metacharacters, and quoted all the same.
    let command = format!("type \"{}\"\r", file.display());
    let start = Instant::now();
    target.text(&command)?;
    let busy_deadline = Instant::now() + FLOOD_START_TIMEOUT;
    while sample(app, &mut peak)? < FLOOD_BUSY_CPU {
        ensure!(
            Instant::now() < busy_deadline,
            "the flood did not start within {FLOOD_START_TIMEOUT:?}"
        );
    }
    let mut posted = Vec::with_capacity(probes);
    for mark in FIRST_PROBE..FIRST_PROBE + probes {
        let at = qpc_ticks();
        target.mark(mark)?;
        posted.push((u32::try_from(mark)?, at));
        let m = app.metrics()?;
        peak = peak.max(mib(m.private_bytes));
        thread::sleep(KEY_GAP);
    }
    // The probes must have been posted while it was flooding, so it must still be running.
    ensure!(
        probes == 0 || sample(app, &mut peak)? >= FLOOD_IDLE_CPU,
        "the flood ended before its {probes} probes were posted; the file is too small"
    );
    let deadline = start + FLOOD_TIMEOUT;
    let mut quiet_since: Option<Instant> = None;
    loop {
        let now = Instant::now();
        ensure!(
            now < deadline,
            "the flood did not end within {FLOOD_TIMEOUT:?}"
        );
        if sample(app, &mut peak)? < FLOOD_IDLE_CPU {
            let since = *quiet_since.get_or_insert(now);
            if since.elapsed() >= FLOOD_QUIET {
                break;
            }
        } else {
            quiet_since = None;
        }
    }
    let end = quiet_since.unwrap_or_else(Instant::now);
    Ok(Flood {
        growth_mib: 0.0,
        peak_mib: peak,
        duration_ms: ms(end - start),
        command_keys: command.chars().count(),
        probes: posted,
    })
}

/// `metrics.json` of the app.
#[derive(Debug)]
struct AppMetrics {
    first_frame_ms: f64,
    /// One entry per key sent, in order; `None` for a key not measured.
    key_latency_ms: Vec<Option<f64>>,
    presents: u64,
    idle_presents: u64,
    /// `(marker value, QPC at delivery)` of each probe the app received.
    marker_delivered_qpc: Vec<(u32, u64)>,
}

fn read_metrics(path: &Path) -> Result<AppMetrics> {
    let text = std::fs::read_to_string(path).context("dolfterm wrote no metrics.json")?;
    let v: serde_json::Value = serde_json::from_str(&text).context("invalid metrics.json")?;
    let number = |key: &str| v[key].as_f64().with_context(|| format!("no `{key}`"));
    let count = |key: &str| v[key].as_u64().with_context(|| format!("no `{key}`"));
    Ok(AppMetrics {
        first_frame_ms: number("first_frame_ms")?,
        key_latency_ms: v["key_latency_ms"]
            .as_array()
            .context("no `key_latency_ms`")?
            .iter()
            .map(|s| match s {
                serde_json::Value::Null => Ok(None),
                s => s.as_f64().map(Some).context("non-numeric latency"),
            })
            .collect::<Result<_>>()?,
        presents: count("presents")?,
        idle_presents: count("idle_presents")?,
        marker_delivered_qpc: v["marker_delivered_qpc"]
            .as_array()
            .context("no `marker_delivered_qpc`")?
            .iter()
            .map(|pair| {
                let n = pair[0].as_u64().and_then(|n| u32::try_from(n).ok());
                n.zip(pair[1].as_u64()).context("invalid probe delivery")
            })
            .collect::<Result<_>>()?,
    })
}

fn run(exe: &Path) -> Result<Report> {
    ensure!(
        exe.is_file(),
        "{} not found; build it with `cargo build --release -p dolf-app`",
        exe.display()
    );
    let work = work_dir()?;
    let flood_file = work.path().join("flood.txt");
    let lines = write_flood_file(&flood_file, FLOOD_BYTES)?;
    ensure!(
        lines >= SCROLLBACK_LINES,
        "one flood ({lines} lines) does not fill the {SCROLLBACK_LINES}-line scrollback"
    );
    let config = write_config(work.path())?;

    // Discarded for the budget (antivirus scan of a freshly linked binary, cold disk cache);
    // reported for information.
    eprintln!("dolf-uibench: warm-up launch");
    let first_launch_ms = first_frame(exe, work.path(), &config, "warmup")?;
    let mut first_frames = Vec::with_capacity(FIRST_FRAME_LAUNCHES);
    for i in 1..FIRST_FRAME_LAUNCHES {
        first_frames.push(first_frame(
            exe,
            work.path(),
            &config,
            &format!("start{i}"),
        )?);
    }

    // A dedicated launch, so the extra tab does not disturb the other scenarios.
    eprintln!("dolf-uibench: second tab");
    let tab_run = start(exe, work.path(), &config, "tab")?;
    let (per_tab_mib, usage_view_mib) = second_tab(&tab_run.app, tab_run.target)?;
    tab_run.close()?;

    // The last measured launch also runs the scenarios.
    let running = start(exe, work.path(), &config, "main")?;
    let (app, target) = (&running.app, running.target);
    eprintln!("dolf-uibench: idle");
    let (idle_private_mib, idle_cpu_ms) = idle(app, target)?;
    eprintln!("dolf-uibench: typing");
    typing(target)?;
    eprintln!("dolf-uibench: flood");
    let flood = flood(app, target, &flood_file)?;
    thread::sleep(SETTLE);

    let metrics = running.close()?;
    first_frames.push(metrics.first_frame_ms);
    eprintln!(
        "dolf-uibench: first frame {first_launch_ms:.1} ms after the build, then {first_frames:.1?} ms"
    );
    let first_frame_ms = median(&first_frames).context("no first-frame samples")?;
    let samples = &metrics.key_latency_ms;
    // One entry per key, in key order: the typing phase (200 x and Escape), then the two `type`
    // command lines. The typing phase is the first ordinals, never a guessed slice.
    let typed = TYPED_KEYS + 1;
    let expected = typed + flood.command_keys;
    let (typed_p95, keys_missing) = key_summary(samples, typed, expected)?;
    let (probe_ms, probes_missing) = probe_latencies(
        &flood.probes,
        &metrics.marker_delivered_qpc,
        qpc_frequency(),
    );
    eprintln!(
        "dolf-uibench: {} keys ({keys_missing} not measured), {} of {} probes delivered, \
         flood {:.0} ms, peak {:.1} MiB",
        samples.len(),
        probe_ms.len(),
        flood.probes.len(),
        flood.duration_ms,
        flood.peak_mib
    );
    let flood_ui_p95 = p95(&probe_ms).context("no UI-latency probe was delivered")?;

    #[allow(clippy::cast_precision_loss)] // small counts
    let counts = (
        metrics.idle_presents as f64,
        metrics.presents as f64,
        samples.len() as f64,
        (keys_missing + probes_missing) as f64,
    );
    Ok(Report::from([
        ("gui_first_frame_ms".to_owned(), first_frame_ms),
        (
            "gui_first_launch_after_build_ms".to_owned(),
            first_launch_ms,
        ),
        ("gui_idle_private_mib".to_owned(), idle_private_mib),
        ("gui_per_tab_private_mib".to_owned(), per_tab_mib),
        ("gui_usage_view_private_mib".to_owned(), usage_view_mib),
        ("gui_idle_cpu_ms_10s".to_owned(), idle_cpu_ms),
        ("gui_idle_presents".to_owned(), counts.0),
        ("gui_key_latency_p95_ms".to_owned(), typed_p95),
        ("gui_key_samples_missing".to_owned(), counts.3),
        ("gui_flood_ui_latency_p95_ms".to_owned(), flood_ui_p95),
        ("gui_flood_private_growth_mib".to_owned(), flood.growth_mib),
        ("gui_flood_peak_private_mib".to_owned(), flood.peak_mib),
        ("gui_flood_ms".to_owned(), flood.duration_ms),
        ("gui_presents".to_owned(), counts.1),
        ("gui_key_samples".to_owned(), counts.2),
    ]))
}

fn parse_args(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<Option<PathBuf>> {
    match (args.next(), args.next(), args.next()) {
        (None, _, _) => Ok(None),
        (Some(flag), Some(exe), None) if flag == "--exe" => Ok(Some(PathBuf::from(exe))),
        _ => bail!("{USAGE}"),
    }
}

fn main() -> ExitCode {
    // The helpers' coordinates and captures in the window's physical pixels.
    ui_probe::init_dpi_awareness();
    if let Err(e) = harden_process() {
        eprintln!("warning: process hardening failed: {e}");
    }
    if os::check_supported_os().is_err() {
        eprintln!(
            "DolfTerm requires Windows 11 22H2 (build 22621) or later; this system is build {}.",
            os::windows_build()
        );
        return ExitCode::from(EXIT_UNSUPPORTED_OS);
    }
    let exe = match parse_args(std::env::args_os().skip(1)) {
        Ok(Some(exe)) => exe,
        Ok(None) => match default_exe() {
            Ok(exe) => exe,
            Err(e) => {
                eprintln!("error: {e:#}");
                return ExitCode::from(EXIT_FAILURE);
            }
        },
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    match run(&exe).and_then(|r| serde_json::to_string(&r).map_err(Into::into)) {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn p95_of_known_samples() {
        let samples: Vec<f64> = (1..=100).rev().map(f64::from).collect();
        assert_eq!(p95(&samples), Some(95.0));
        assert_eq!(p95(&[7.0]), Some(7.0));
        // Nearest rank: ceil(0.95 * 20) = 19th of 20.
        let twenty: Vec<f64> = (1..=20).map(f64::from).collect();
        assert_eq!(p95(&twenty), Some(19.0));
        assert_eq!(p95(&[]), None);
    }

    #[test]
    fn key_summary_slices_by_ordinal_and_counts_missing() {
        // Two typing keys (one missing), then a command-line key.
        let (p95, missing) = key_summary(&[Some(1.0), None, Some(3.0), Some(100.0)], 3, 4).unwrap();
        assert_eq!(p95, 3.0);
        assert_eq!(missing, 1);
        let (_, none) = key_summary(&[Some(1.0), Some(2.0)], 2, 2).unwrap();
        assert_eq!(none, 0);
        // A key the app never recorded at all is an error, not a shifted slice.
        assert!(key_summary(&[Some(1.0)], 1, 2).is_err());
        // Every typing key missing: no p95.
        assert!(key_summary(&[None, None], 2, 2).is_err());
    }

    #[test]
    fn probe_latencies_pair_by_value() {
        // 10 000 ticks per second: 1 tick = 0.1 ms.
        let posted = [(2, 1_000), (3, 2_000), (4, 3_000)];
        let delivered = [(3, 2_500), (2, 1_100), (2, 9_000)];
        let (ms, missing) = probe_latencies(&posted, &delivered, 10_000);
        assert_eq!(ms.len(), 2);
        assert!(
            (ms[0] - 10.0).abs() < 1e-9 && (ms[1] - 50.0).abs() < 1e-9,
            "{ms:?}"
        );
        assert_eq!(missing, 1);
    }

    #[test]
    fn median_of_known_samples() {
        assert_eq!(median(&[300.0, 120.0, 130.0]), Some(130.0));
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
        assert_eq!(median(&[7.0]), Some(7.0));
        assert_eq!(median(&[]), None);
    }

    #[test]
    fn one_flood_saturates_the_default_scrollback() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.txt");
        let lines = write_flood_file(&path, FLOOD_BYTES).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), lines);
        assert!(lines >= SCROLLBACK_LINES, "{lines} lines");
    }

    #[test]
    fn refuses_to_post_when_window_not_owned() {
        // The desktop window, named as if this process owned it: every post is refused.
        let foreign = Target {
            hwnd: ui_probe::desktop_window(),
            pid: std::process::id(),
        };
        let refused = |r: Result<()>| {
            r.unwrap_err()
                .downcast_ref::<ui_probe::PlatformError>()
                .is_some_and(|e| matches!(e, ui_probe::PlatformError::WindowNotOwned { .. }))
        };
        assert!(refused(foreign.char('x')));
        assert!(refused(foreign.text("exit\r")));
        assert!(refused(foreign.key(VK_ESCAPE)));
        assert!(refused(foreign.mark(MARK_IDLE_START)));
        assert!(refused(foreign.close()));
    }

    #[test]
    fn flood_paths_are_plain() {
        assert!(is_plain_path(Path::new(
            r"C:\Users\x\AppData\Local\Temp\dolf-uibench-a1B2\flood.txt"
        )));
        for bad in [
            r"C:\Users\John Smith\Temp\flood.txt",
            r"C:\a&b\flood.txt",
            r"C:\a%PATH%\flood.txt",
            r#"C:\a"b\flood.txt"#,
            r"C:\a^b\flood.txt",
        ] {
            assert!(!is_plain_path(Path::new(bad)), "{bad}");
        }
    }

    #[test]
    fn flood_file_has_the_requested_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.txt");
        write_flood_file(&path, 10_000).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 10_000);
        assert!(bytes.iter().all(u8::is_ascii));
    }

    #[test]
    fn exe_flag_is_parsed() {
        let p = |a: &[&str]| parse_args(a.iter().map(std::ffi::OsString::from));
        assert_eq!(p(&[]).unwrap(), None);
        assert_eq!(
            p(&["--exe", r"C:\x\dolfterm.exe"]).unwrap(),
            Some(PathBuf::from(r"C:\x\dolfterm.exe"))
        );
        assert!(p(&["--exe"]).is_err());
        assert!(p(&["--bogus", "x"]).is_err());
        assert!(p(&["--exe", "a", "b"]).is_err());
    }
}
