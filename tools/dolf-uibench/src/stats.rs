//! Percentiles and how the figures are told.

use anyhow::{Context, Result, ensure};

/// Nearest-rank 95th percentile; `None` for no samples.
pub(super) fn p95(samples: &[f64]) -> Option<f64> {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = (sorted.len() * 95).div_ceil(100).checked_sub(1)?;
    sorted.get(rank).copied()
}

/// Median (mean of the two middle values for an even count); `None` for no samples.
pub(super) fn median(samples: &[f64]) -> Option<f64> {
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
pub(super) fn key_summary(
    latencies: &[Option<f64>],
    typed: usize,
    expected: usize,
) -> Result<(f64, usize)> {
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
pub(super) fn probe_latencies(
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
