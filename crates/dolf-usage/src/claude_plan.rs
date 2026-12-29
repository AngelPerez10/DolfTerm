//! The plan limits of Claude Code, out of what it answers to its own `/usage`. Whoever runs it
//! gives the answer here: nothing is run, no network and no credential is touched. Only the two
//! percentages and when they start again are kept.

use std::fs;
use std::io;
use std::path::Path;

use dolf_platform::fsutil::{read_bounded, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::clock::parse_iso_ms;
use crate::walk::{is_here, is_local};
use crate::{Agent, PlanLimit};

const MAX_CACHE_BYTES: u64 = 512;
const CACHE: &str = "claude-quota.json";
/// The windows of the whole plan, as Claude Code names them, and their minutes.
const FIVE_HOURS: (&str, u32) = ("session", 300);
const SEVEN_DAYS: (&str, u32) = ("weekly_all", 10_080);

/// What Claude Code did when it was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// It said the limits, and they are kept.
    Limits,
    /// It said none: no session, or a plan without them. What was kept stays.
    Nothing,
    /// It took the question for a task, which spends the plan: it must not be asked again.
    Task,
}

/// A line of `--output-format stream-json`. The rest of its fields are not looked at.
#[derive(Deserialize)]
struct Line {
    usage_report: Option<Value>,
    num_turns: Option<u64>,
}

/// One of `usage_report.rate_limits.limits`.
#[derive(Deserialize)]
struct Report {
    kind: String,
    percent: f64,
    /// `None` while the window has not started: it does with the next task.
    resets_at: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Window {
    used_permille: u32,
    resets_at: Option<i64>,
}

impl Window {
    fn of(report: &Report) -> Option<Window> {
        if !(0.0..).contains(&report.percent) {
            return None;
        }
        // Over the limit nothing is left either.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0 to 1000
        let used_permille = (report.percent.min(100.0) * 10.0).round() as u32;
        let resets_at = match &report.resets_at {
            Some(at) => Some(parse_iso_ms(at)? / 1000),
            None => None,
        };
        Some(Window {
            used_permille,
            resets_at,
        })
    }

    /// Until when this window, `minutes` long and read at `seen`, says how much is spent. One that
    /// had not started cannot end before a whole window from then.
    fn until(self, minutes: u32, seen: i64) -> Option<i64> {
        let whole = i64::from(minutes) * 60;
        match self.resets_at {
            Some(at) => (at > seen && at.saturating_sub(seen) <= whole + 300).then_some(at),
            None => (self.used_permille == 0).then(|| seen.saturating_add(whole)),
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Quotas {
    seen: i64,
    five_hour: Option<Window>,
    seven_day: Option<Window>,
}

impl Quotas {
    /// Only what still holds at `now`; `None` if nothing does.
    fn checked(mut self, now: i64) -> Option<Self> {
        if now <= 0 || self.seen <= 0 || self.seen > now.saturating_add(300) {
            return None;
        }
        let holds = |w: &Window, minutes| {
            w.used_permille <= 1000 && w.until(minutes, self.seen).is_some_and(|at| at > now)
        };
        self.five_hour = self.five_hour.filter(|w| holds(w, FIVE_HOURS.1));
        self.seven_day = self.seven_day.filter(|w| holds(w, SEVEN_DAYS.1));
        (self.five_hour.is_some() || self.seven_day.is_some()).then_some(self)
    }
}

/// The limits in `report`. A window that is not understood does not discard the other one.
fn quotas(report: &Value, seen: i64) -> Quotas {
    let limits = report.pointer("/rate_limits/limits");
    let limits = limits.and_then(Value::as_array).map(Vec::as_slice);
    let window = |kind: &str| {
        let mut reports = limits.unwrap_or_default().iter();
        let report =
            reports.find_map(|l| Report::deserialize(l).ok().filter(|r| r.kind == kind))?;
        Window::of(&report)
    };
    Quotas {
        seen,
        five_hour: window(FIVE_HOURS.0),
        seven_day: window(SEVEN_DAYS.0),
    }
}

/// Keeps in `dir` the limits that `output` says, which is what `claude -p /usage` wrote with
/// `--output-format stream-json`.
///
/// # Errors
/// If they cannot be written, or `dir` is not a folder of this computer.
pub fn keep(output: &[u8], dir: &Path, now: i64) -> io::Result<Answer> {
    if !is_local(dir) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut answer = Answer::Nothing;
    for line in output.split(|&b| b == b'\n') {
        let Ok(line) = serde_json::from_slice::<Line>(line) else {
            continue;
        };
        if line.num_turns.is_some_and(|n| n > 0) {
            return Ok(Answer::Task);
        }
        let quotas = line.usage_report.map(|report| quotas(&report, now));
        if let Some(quotas) = quotas.and_then(|q| q.checked(now)) {
            write_atomic(&dir.join(CACHE), &serde_json::to_vec(&quotas)?)?;
            answer = Answer::Limits;
        }
    }
    Ok(answer)
}

fn read(dir: &Path, now: i64) -> Option<Quotas> {
    if !is_local(dir) {
        return None;
    }
    let path = dir.join(CACHE);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || !is_here(&meta) {
        return None;
    }
    let bytes = read_bounded(&path, MAX_CACHE_BYTES).ok()??;
    serde_json::from_str::<Quotas>(&bytes).ok()?.checked(now)
}

/// The plan limits in the same units as those read from Codex logs.
#[must_use]
pub fn limits(dir: &Path, now: i64) -> Vec<PlanLimit> {
    let Some(q) = read(dir, now) else {
        return Vec::new();
    };
    [(FIVE_HOURS.1, q.five_hour), (SEVEN_DAYS.1, q.seven_day)]
        .into_iter()
        .filter_map(|(minutes, w)| {
            let w = w?;
            Some(PlanLimit {
                agent: Agent::Claude,
                model: None,
                window_minutes: minutes,
                used_permille: w.used_permille,
                resets_at: w.until(minutes, q.seen)?,
                started: w.resets_at.is_some(),
                seen_ms: q.seen.saturating_mul(1000),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
