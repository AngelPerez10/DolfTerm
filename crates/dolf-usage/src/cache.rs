//! What earlier scans added up: `usage.json`.
//!
//! It spares reading again the logs that did not change, and it remembers the ones the agent
//! deleted (Claude Code does after 30 days). It holds sums and model names, never a path: a log
//! goes by the hash of its name.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use dolf_platform::fsutil::{read_bounded, write_atomic};
use serde::{Deserialize, Serialize};

use crate::clock::Slot;
use crate::limits::MAX_LIMITS;
use crate::tally::{Counts, MAX_MODELS, Sums, model_name};
use crate::{Agent, PlanLimit};

/// The format of the file. An older one is not read, and the past it held is lost: change it
/// only with a way to convert the old one.
const FORMAT: u32 = 1;
/// Bump it with any change of the prices or of what the readers count: the logs still on disk
/// are read again.
pub(crate) const READING: u32 = 3;
const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// The most that is read from a log.
const MAX_PERMILLE: u32 = 10_000;

/// What one log added up to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) size: u64,
    pub(crate) modified: i64,
    /// The [`READING`] it was read with.
    pub(crate) reading: u32,
    pub(crate) sums: Sums,
    /// Hashes of the responses this log is the one to count (see [`crate::scan`]).
    pub(crate) ids: Vec<u64>,
    pub(crate) limits: Vec<PlanLimit>,
}

pub(crate) type Cache = BTreeMap<(Agent, u64), Entry>;

#[derive(Serialize, Deserialize)]
struct File {
    format: u32,
    logs: Vec<LogLine>,
}

#[derive(Serialize, Deserialize)]
struct LogLine {
    agent: String,
    /// Hexadecimal, like `ids`: JSON numbers lose precision over 2^53 in other readers.
    key: String,
    size: u64,
    modified: i64,
    reading: u32,
    models: Vec<String>,
    hours: Vec<HourLine>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    ids: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    limits: Vec<LimitLine>,
}

/// Day, hour, model; input, cached, output; turns, tasks; milliseconds; cost, unpriced.
#[derive(Serialize, Deserialize)]
struct HourLine(i32, u8, usize, u64, u64, u64, u32, u32, u64, u64, u32);

/// Model (empty for the whole plan), window, spent, reset, seen.
#[derive(Serialize, Deserialize)]
struct LimitLine(String, u32, u32, i64, i64);

/// All that is read of a file of another version.
#[derive(Deserialize)]
struct Header {
    format: u32,
}

/// Reads the cache: what it remembers, or nothing if it cannot be used, and whether it may be
/// written over. It is the only memory of the logs the agent deleted, so a file that cannot be
/// read now, or that a newer version wrote, is left as it is, and a damaged one is set aside.
pub(crate) fn load(path: &Path) -> (Cache, bool) {
    let text = match read_bounded(path, MAX_BYTES) {
        Ok(Some(text)) => text,
        Ok(None) => return (Cache::new(), true),
        Err(e) => {
            tracing::warn!(kind = ?e.kind(), "usage cache not read");
            let damaged = e.kind() == io::ErrorKind::InvalidData;
            return (Cache::new(), damaged && set_aside(path));
        }
    };
    match serde_json::from_str::<File>(&text) {
        Ok(f) if f.format == FORMAT => (f.logs.into_iter().filter_map(parse).collect(), true),
        other => {
            let format = serde_json::from_str::<Header>(&text).map_or(FORMAT, |h| h.format);
            // Where, never what: the text of the error can quote the file.
            let at = other.err().map_or((0, 0), |e| (e.line(), e.column()));
            tracing::warn!(format, line = at.0, column = at.1, "usage cache not usable");
            (Cache::new(), format <= FORMAT && set_aside(path))
        }
    }
}

/// Moves a damaged cache out of the way, over an older one.
fn set_aside(path: &Path) -> bool {
    std::fs::rename(path, path.with_extension("json.damaged")).is_ok()
}

fn parse(l: LogLine) -> Option<((Agent, u64), Entry)> {
    let agent = Agent::ALL.into_iter().find(|a| a.slug() == l.agent)?;
    let key = u64::from_str_radix(&l.key, 16).ok()?;
    let mut sums = Sums {
        // The names are drawn: they are checked again, whoever wrote the file.
        models: l
            .models
            .iter()
            .take(MAX_MODELS + 1)
            .map(|m| model_name(m))
            .collect(),
        hours: BTreeMap::new(),
    };
    for h in l.hours {
        if h.1 > 23 || h.2 >= sums.models.len() {
            return None;
        }
        let counts = Counts {
            input: h.3,
            cached: h.4.min(h.3),
            output: h.5,
            turns: h.6,
            tasks: h.7,
            ms: h.8,
            cost_nano: h.9,
            unpriced: h.10,
        };
        let slot = Slot {
            day: h.0,
            hour: h.1,
        };
        sums.hours.entry((slot, h.2)).or_default().add(&counts);
    }
    let ids = l
        .ids
        .as_bytes()
        .chunks(16)
        .map(|c| u64::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
        .collect::<Option<Vec<u64>>>()?;
    let limits = l
        .limits
        .into_iter()
        .take(MAX_LIMITS)
        .map(|x| PlanLimit {
            agent,
            model: (!x.0.is_empty()).then(|| model_name(&x.0)),
            window_minutes: x.1,
            used_permille: x.2.min(MAX_PERMILLE),
            resets_at: x.3,
            started: true,
            seen_ms: x.4,
        })
        .collect();
    let entry = Entry {
        size: l.size,
        modified: l.modified,
        reading: l.reading,
        sums,
        ids,
        limits,
    };
    Some(((agent, key), entry))
}

/// Writes the cache.
///
/// # Errors
/// Any error writing it, and `FileTooLarge` if [`load`] would refuse it.
pub(crate) fn save(path: &Path, cache: &Cache) -> io::Result<()> {
    use std::fmt::Write as _;
    let logs = cache
        .iter()
        .map(|((agent, key), e)| LogLine {
            agent: agent.slug().to_owned(),
            key: format!("{key:016x}"),
            size: e.size,
            modified: e.modified,
            reading: e.reading,
            models: e.sums.models.clone(),
            hours: e
                .sums
                .hours
                .iter()
                .map(|(&(slot, model), c)| {
                    HourLine(
                        slot.day,
                        slot.hour,
                        model,
                        c.input,
                        c.cached,
                        c.output,
                        c.turns,
                        c.tasks,
                        c.ms,
                        c.cost_nano,
                        c.unpriced,
                    )
                })
                .collect(),
            ids: e.ids.iter().fold(String::new(), |mut s, id| {
                let _ = write!(s, "{id:016x}");
                s
            }),
            limits: e
                .limits
                .iter()
                .map(|l| {
                    LimitLine(
                        l.model.clone().unwrap_or_default(),
                        l.window_minutes,
                        l.used_permille,
                        l.resets_at,
                        l.seen_ms,
                    )
                })
                .collect(),
        })
        .collect();
    let text = serde_json::to_vec(&File {
        format: FORMAT,
        logs,
    })
    .map_err(io::Error::other)?;
    if text.len() as u64 > MAX_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    write_atomic(path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Cache {
        let mut sums = Sums::default();
        let m = sums.model("claude-opus-5-6");
        let counts = Counts {
            input: 5,
            cached: 4,
            output: 3,
            turns: 2,
            tasks: 1,
            ms: 9,
            cost_nano: u64::MAX,
            unpriced: 1,
        };
        let slot = Slot {
            day: 20_815,
            hour: 23,
        };
        sums.hours.insert((slot, m), counts);
        let limit = PlanLimit {
            agent: Agent::Codex,
            model: Some("gpt-6-codex-spark".into()),
            window_minutes: 300,
            used_permille: 75,
            resets_at: 1_799_000_000,
            started: true,
            seen_ms: 1_798_480_436_045,
        };
        let entry = Entry {
            size: 10,
            modified: 20,
            reading: READING,
            sums,
            ids: vec![0, u64::MAX, 7],
            limits: vec![limit],
        };
        let plain = Entry {
            limits: Vec::new(),
            ..entry.clone()
        };
        Cache::from([
            ((Agent::Claude, 1), plain),
            ((Agent::Codex, u64::MAX), entry),
        ])
    }

    #[test]
    fn a_saved_cache_loads_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("usage.json");
        save(&path, &sample()).unwrap();
        assert_eq!(load(&path), (sample(), true));
    }

    #[test]
    fn a_useless_cache_is_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.json");
        assert_eq!(load(&path), (Cache::new(), true));
        for bad in [
            "",
            "{",
            "[]",
            r#"{"format":1}"#,
            r#"{"format":0,"logs":[]}"#,
        ] {
            std::fs::write(&path, bad).unwrap();
            assert_eq!(load(&path), (Cache::new(), true), "{bad}");
            assert!(!path.exists(), "set aside");
        }
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert_eq!(load(&path), (Cache::new(), true));
        let big = std::fs::File::create(&path).unwrap();
        big.set_len(MAX_BYTES + 1).unwrap();
        drop(big);
        assert_eq!(load(&path), (Cache::new(), true));
        // A newer version's, whatever else it says, stays where it is.
        for newer in [r#"{"format":2,"logs":[]}"#, r#"{"format":2,"logs":7}"#] {
            std::fs::write(&path, newer).unwrap();
            assert_eq!(load(&path), (Cache::new(), false), "{newer}");
            assert!(path.exists());
        }
    }

    #[test]
    fn a_damaged_entry_is_dropped_alone_and_names_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.json");
        let log = |key: &str, model: &str, hour: u8, index: usize, ids: &str| {
            format!(
                r#"{{"agent":"claude","key":"{key}","size":1,"modified":1,"reading":1,"models":["{model}"],"hours":[[1,{hour},{index},1,9,1,1,1,1,1,0]],"ids":"{ids}"}}"#
            )
        };
        let logs = [
            log("1", "a\\u202eb", 0, 0, ""),
            log("2", "m", 24, 0, ""),
            log("3", "m", 0, 1, ""),
            log("4", "m", 0, 0, "xyz"),
            log("5", "m", 0, 0, "é"),
            log("zz", "m", 0, 0, ""),
        ];
        let text = format!(r#"{{"format":1,"logs":[{}]}}"#, logs.join(","));
        std::fs::write(&path, text).unwrap();
        let (cache, _) = load(&path);
        assert_eq!(cache.len(), 1);
        let e = &cache[&(Agent::Claude, 1)];
        assert_eq!(e.sums.models, ["other"]);
        assert!(e.sums.hours.values().all(|c| c.cached <= c.input));
    }
}
