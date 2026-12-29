//! How the spending of each weekly plan goes: the readings of its limit since the window began,
//! which no agent keeps. Only percentages and times are kept, in the data folder.

use std::fs;
use std::io;
use std::path::Path;

use dolf_platform::fsutil::{read_bounded, write_atomic};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::walk::{is_here, is_local};
use crate::{Agent, PlanLimit};

const FILE: &str = "plan-pace.json";
const MAX_BYTES: u64 = 64 * 1024;
const WEEK_MINUTES: u32 = 10_080;
const WEEK_SECS: i64 = 7 * 24 * 3600;
/// Readings closer than this to the one before the last take the place of the last one.
const BETWEEN: i64 = 30 * 60;
/// A week of them, and some more.
const MAX_POINTS: usize = 400;
/// The same window may be said to end some seconds sooner or later.
const SAME_WINDOW: i64 = 3600;
const MAX_PERMILLE: u32 = 10_000;

/// The readings of a weekly limit since its window began, in Unix seconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pace {
    pub agent: Agent,
    pub starts_at: i64,
    pub resets_at: i64,
    /// When each one was read, and what was spent, in thousandths. Never empty, oldest first.
    pub points: Vec<(i64, u32)>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Kept {
    agent: String,
    resets_at: i64,
    points: Vec<(i64, u32)>,
}

impl Kept {
    /// Whether it is what this module writes, so that whoever draws it need not check it.
    fn is_sound(&self) -> bool {
        let starts_at = self.resets_at.saturating_sub(WEEK_SECS);
        let inside = |&(at, used): &(i64, u32)| {
            (starts_at..=self.resets_at).contains(&at) && used <= MAX_PERMILLE
        };
        self.resets_at > 0
            && self.points.len() <= MAX_POINTS
            && self.points.iter().all(inside)
            && self.points.is_sorted_by(|a, b| a.0 < b.0)
    }

    /// Adds what `limit` says.
    fn add(&mut self, limit: &PlanLimit) {
        let at = limit.seen_ms / 1000;
        if (self.resets_at - limit.resets_at).abs() > SAME_WINDOW {
            self.points.clear();
        }
        if self.points.last().is_some_and(|last| last.0 >= at) {
            return;
        }
        self.resets_at = limit.resets_at;
        let starts_at = self.resets_at.saturating_sub(WEEK_SECS);
        self.points.retain(|p| p.0 >= starts_at);
        if let [.., before, last] = self.points[..]
            && (last.0 - before.0 < BETWEEN || self.points.len() == MAX_POINTS)
        {
            self.points.pop();
        }
        self.points.push((at, limit.used_permille));
    }
}

fn read(dir: &Path) -> Vec<Kept> {
    let path = dir.join(FILE);
    let ours = fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && is_here(&m));
    if !ours {
        return Vec::new();
    }
    let text = read_bounded(&path, MAX_BYTES).ok().flatten();
    let kept = text.and_then(|t| serde_json::from_str::<Vec<Kept>>(&t).ok());
    kept.unwrap_or_default()
        .into_iter()
        .filter(Kept::is_sound)
        .collect()
}

/// Whether `limit` is the weekly one of a whole plan, in a window that is open at `now`.
fn is_weekly(limit: &PlanLimit, now: i64) -> bool {
    let seen = limit.seen_ms / 1000;
    limit.model.is_none()
        && limit.window_minutes == WEEK_MINUTES
        && limit.started
        && limit.used_permille <= MAX_PERMILLE
        && limit.resets_at > now
        && limit.resets_at.saturating_sub(WEEK_SECS) <= seen
        && seen <= now.saturating_add(300)
}

/// Adds `limits`, read at `now`, to the readings kept in `dir`, and returns those of the windows
/// that are open. A window without a reading in `limits` is not returned.
#[must_use]
pub fn record(dir: &Path, limits: &[PlanLimit], now: i64) -> Vec<Pace> {
    if !is_local(dir) {
        return Vec::new();
    }
    let before = read(dir);
    let mut kept = Vec::new();
    let mut paces = Vec::new();
    for agent in Agent::ALL {
        let old = before.iter().find(|k| k.agent == agent.slug()).cloned();
        let limit = limits
            .iter()
            .find(|l| l.agent == agent && is_weekly(l, now));
        let Some(limit) = limit else {
            kept.extend(old);
            continue;
        };
        let mut all = old.unwrap_or_else(|| Kept {
            agent: agent.slug().to_owned(),
            resets_at: limit.resets_at,
            points: Vec::new(),
        });
        all.add(limit);
        paces.push(Pace {
            agent,
            starts_at: all.resets_at.saturating_sub(WEEK_SECS),
            resets_at: all.resets_at,
            points: all.points.clone(),
        });
        kept.push(all);
    }
    if kept != before
        && let Err(err) = save(dir, &kept)
    {
        warn!(code = err.raw_os_error(), "plan pace not saved");
    }
    paces
}

fn save(dir: &Path, kept: &[Kept]) -> io::Result<()> {
    write_atomic(&dir.join(FILE), &serde_json::to_vec(kept)?)
}

#[cfg(test)]
mod tests;
