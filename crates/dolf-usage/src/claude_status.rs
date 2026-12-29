//! Read only the numeric plan windows in Claude Code's status line input.
//! There is no network request, no authentication and no transcript in the cache.

use std::fs;
use std::io::{self, Read};
use std::path::Path;

use dolf_platform::fsutil::{read_bounded, write_atomic};
use serde::{Deserialize, Serialize};

use crate::walk::{is_here, is_local};
use crate::{Agent, PlanLimit};

const MAX_STATUS_BYTES: u64 = 256 * 1024;
const MAX_CACHE_BYTES: u64 = 512;
const CACHE: &str = "claude-quota.json";

#[derive(Deserialize)]
struct Input {
    rate_limits: Option<Limits>,
}

#[derive(Deserialize)]
struct Limits {
    #[serde(default, deserialize_with = "window")]
    five_hour: Option<Window>,
    #[serde(default, deserialize_with = "window")]
    seven_day: Option<Window>,
}

#[derive(Deserialize)]
struct Report {
    used_percentage: f64,
    resets_at: i64,
}

#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Window {
    used_permille: u32,
    resets_at: i64,
}

/// A malformed individual window must not discard the other one.
fn window<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<Window>, D::Error> {
    let value = serde_json::Value::deserialize(de)?;
    let Ok(report) = serde_json::from_value::<Report>(value) else {
        return Ok(None);
    };
    if !(0.0..=100.0).contains(&report.used_percentage) {
        return Ok(None);
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let used_permille = (report.used_percentage * 10.0).round() as u32;
    Ok(Some(Window {
        used_permille,
        resets_at: report.resets_at,
    }))
}

impl Window {
    fn current(self, minutes: u32, now: i64) -> bool {
        self.used_permille <= 1000
            && self.resets_at > now
            && self.resets_at.saturating_sub(now) <= i64::from(minutes) * 60 + 300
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
    fn checked(mut self, now: i64) -> Option<Self> {
        if now <= 0 || self.seen <= 0 || self.seen > now.saturating_add(300) {
            return None;
        }
        let valid = |w: Window, minutes| w.current(minutes, self.seen) && w.current(minutes, now);
        self.five_hour = self.five_hour.filter(|w| valid(*w, 300));
        self.seven_day = self.seven_day.filter(|w| valid(*w, 10_080));
        (self.five_hour.is_some() || self.seven_day.is_some()).then_some(self)
    }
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

/// Reads one bounded status line message on stdin. Only sanitized numbers are
/// written under the application's own data folder, and only when they change.
/// Missing windows are not zero usage.
///
/// # Errors
/// Returns an I/O error if a message or its small cache cannot be read or written.
pub fn receive(input: impl Read, dir: &Path, now: i64) -> io::Result<()> {
    if !is_local(dir) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut bytes = Vec::new();
    input.take(MAX_STATUS_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_STATUS_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let Ok(Input {
        rate_limits: Some(limits),
    }) = serde_json::from_slice::<Input>(&bytes)
    else {
        return Ok(());
    };
    let value = Quotas {
        seen: now,
        five_hour: limits.five_hour,
        seven_day: limits.seven_day,
    };
    let Some(quotas) = value.checked(now) else {
        return Ok(());
    };
    if let Some(old) = read(dir, now)
        && (old.seen > now
            || (old.five_hour, old.seven_day) == (quotas.five_hour, quotas.seven_day))
    {
        return Ok(());
    }
    write_atomic(&dir.join(CACHE), &serde_json::to_vec(&quotas)?)
}

/// The plan limits in the same units as those read from Codex logs.
#[must_use]
pub fn limits(dir: &Path, now: i64) -> Vec<PlanLimit> {
    let Some(q) = read(dir, now) else {
        return Vec::new();
    };
    [(300, q.five_hour), (10_080, q.seven_day)]
        .into_iter()
        .filter_map(|(minutes, w)| {
            let w = w?;
            Some(PlanLimit {
                agent: Agent::Claude,
                model: None,
                window_minutes: minutes,
                used_permille: w.used_permille,
                resets_at: w.resets_at,
                seen_ms: q.seen.saturating_mul(1000),
            })
        })
        .collect()
}

/// Only inspect presence of the setting. No user configuration values are kept
/// or forwarded. Treat invalid, linked and cloud-only settings as unknown.
#[must_use]
pub fn can_supply_status(home: &Path, project: &Path) -> bool {
    use std::io::ErrorKind;
    #[derive(Deserialize)]
    struct Settings {
        #[serde(default, rename = "statusLine", deserialize_with = "present")]
        status_line: bool,
    }
    fn present<'de, D: serde::Deserializer<'de>>(de: D) -> Result<bool, D::Error> {
        serde::de::IgnoredAny::deserialize(de)?;
        Ok(true)
    }
    use std::os::windows::fs::MetadataExt;
    const REPARSE_POINT: u32 = 0x400;
    let local = |meta: &fs::Metadata| meta.file_attributes() & REPARSE_POINT == 0 && is_here(meta);
    if !is_local(home) || !is_local(project) {
        return false;
    }
    // A project with custom settings keeps full control. Never open project files.
    for dir in project.ancestors().take(64) {
        if dir.as_os_str().eq_ignore_ascii_case(home.as_os_str()) {
            break;
        }
        let config = dir.join(".claude");
        match fs::symlink_metadata(&config) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Ok(m) if m.is_dir() && local(&m) => {}
            _ => return false,
        }
        for file in ["settings.json", "settings.local.json"] {
            let metadata = fs::symlink_metadata(config.join(file));
            if !matches!(metadata,Err(e) if e.kind()==ErrorKind::NotFound) {
                return false;
            }
        }
    }
    if project.components().count() > 64 {
        return false;
    }
    let dir = home.join(".claude");
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => return true,
        Ok(m) if m.is_dir() && local(&m) => {}
        _ => return false,
    }
    for name in ["settings.json", "settings.local.json"] {
        let path = dir.join(name);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Ok(m) if m.is_file() && local(&m) && m.len() <= MAX_STATUS_BYTES => {}
            _ => return false,
        }
        let Ok(file) = fs::File::open(&path) else {
            return false;
        };
        let parsed = serde_json::from_reader::<_, Settings>(io::BufReader::new(
            file.take(MAX_STATUS_BYTES + 1),
        ));
        if !matches!(parsed, Ok(Settings { status_line: false })) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests;
