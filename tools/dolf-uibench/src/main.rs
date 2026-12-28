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

mod app;
mod flood;
mod scenarios;
mod stats;

use std::collections::BTreeMap;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use dolf_platform::metrics::qpc_frequency;
use dolf_platform::{harden_process, os};

use app::start;
use dolf_uiprobe as ui_probe;
use flood::{FLOOD_BYTES, SCROLLBACK_LINES, flood};
use scenarios::{TYPED_KEYS, first_frame, idle, second_tab, typing};
use stats::{key_summary, median, p95, probe_latencies};

const EXIT_FAILURE: u8 = 1;

const EXIT_USAGE: u8 = 2;

const EXIT_UNSUPPORTED_OS: u8 = 3;

const USAGE: &str = "usage: dolf-uibench [--exe <dolfterm.exe>]";

const MIB: f64 = 1_048_576.0;

/// Launches whose `first_frame_ms` is measured (the median is reported), after one discarded
/// warm-up launch: the first launch after a fresh link is dominated by the antivirus scan of the
/// new binary and a cold disk cache.
const FIRST_FRAME_LAUNCHES: usize = 3;

/// Time for the last keys of a phase to be echoed and presented.
const SETTLE: Duration = Duration::from_millis(1500);

/// Metric name to value, serialised as a flat JSON object.
type Report = BTreeMap<String, f64>;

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
mod tests;
