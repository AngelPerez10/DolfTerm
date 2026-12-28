//! Output floods.

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use dolf_platform::metrics::qpc_ticks;

use super::app::{App, Target};
use super::scenarios::KEY_GAP;
use super::{SETTLE, mib, ms};

pub(super) const VK_RETURN: u16 = 0x0D;

/// UI-latency probes posted during the second flood, with marker values from [`FIRST_PROBE`].
const FLOOD_PROBES: usize = 50;

const FIRST_PROBE: usize = 2;

pub(super) const FLOOD_BYTES: usize = 8 << 20;

/// `dolf_config`'s default `scrollback_lines`, kept by the bench's configuration.
pub(super) const SCROLLBACK_LINES: usize = 10_000;

/// The flood counts as started once the app burns this much CPU in [`SAMPLE`].
const FLOOD_BUSY_CPU: Duration = Duration::from_millis(10);

/// The flood counts as over after [`FLOOD_QUIET`] with less CPU than this per [`SAMPLE`].
const FLOOD_IDLE_CPU: Duration = Duration::from_millis(3);

const FLOOD_QUIET: Duration = Duration::from_secs(1);

const FLOOD_START_TIMEOUT: Duration = Duration::from_secs(10);

const FLOOD_TIMEOUT: Duration = Duration::from_secs(180);

const SAMPLE: Duration = Duration::from_millis(100);

/// The flood's measurements.
#[derive(Debug)]
pub(super) struct Flood {
    pub(super) growth_mib: f64,
    pub(super) peak_mib: f64,
    pub(super) duration_ms: f64,
    /// Characters of the `type` command lines (each one is a measured key too).
    pub(super) command_keys: usize,
    /// `(marker value, QPC at the post)` of each probe.
    pub(super) probes: Vec<(u32, u64)>,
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
pub(super) fn flood(app: &App, target: Target, file: &Path) -> Result<Flood> {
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
