//! Reads what changed, remembers the rest and adds it all up.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, BufReader};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::cache::{self, Cache, Entry, READING};
use crate::limits::Limits;
use crate::tally::Counts;
use crate::walk::{Log, Roots, logs};
use crate::{Agent, LocalClock, PlanLimit, claude, codex};

const READ_BUFFER: usize = 64 * 1024;

/// What an agent did with a model in one local hour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The agent.
    pub agent: Agent,
    /// The model, normalised by [`crate::model_name`].
    pub model: String,
    /// The local day, in days since 1970-01-01.
    pub day: i32,
    /// The local hour, 0 to 23.
    pub hour: u8,
    /// Tokens sent to the model, cached or not.
    pub input: u64,
    /// The part of `input` read from the cache.
    pub cached: u64,
    /// Tokens the model wrote.
    pub output: u64,
    /// Responses.
    pub turns: u32,
    /// Things the user asked for that got a response.
    pub tasks: u32,
    /// Working time in milliseconds (an estimate for Claude Code).
    pub ms: u64,
    /// Estimated cost of the priced responses, in billionths of a dollar.
    pub cost_nano: u64,
    /// Responses of a model without a known price, left out of `cost_nano`.
    pub unpriced: u32,
}

/// What a scan did, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Logs on disk.
    pub logs: usize,
    /// The ones that were read.
    pub read: usize,
    /// Their bytes.
    pub bytes: u64,
    /// The ones that could not be read.
    pub failed: usize,
    /// Whether some were left out: too many or too long.
    pub partial: bool,
}

/// Everything the agents left written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Ordered by agent, day, hour and model.
    pub rows: Vec<Row>,
    /// The newest reading of each limit, past ones included.
    pub limits: Vec<PlanLimit>,
    /// What the scan did.
    pub stats: Stats,
}

/// Adds up every log under `roots`, reading only the ones that changed since the cache at
/// `cache_path` was written, and updates it. `None` if `stop` was set meanwhile: then nothing is
/// written.
///
/// A conversation that was forked or resumed can hold a copy of another one's responses. Each is
/// counted in a single log, the first that was read with it.
#[must_use]
pub fn scan(
    roots: &Roots,
    cache_path: Option<&Path>,
    clock: &mut LocalClock,
    stop: &AtomicBool,
) -> Option<Usage> {
    let (mut cache, writable) = cache_path.map_or_default(cache::load);
    let (found, partial) = logs(roots, stop);
    let mut stats = Stats {
        logs: found.len(),
        partial,
        ..Stats::default()
    };
    let changed: Vec<&Log> = found
        .iter()
        .filter(|log| !is_current(&cache, log))
        .collect();
    // Which log counts each response. Only to read: most times nothing changed.
    let mut owners: HashMap<u64, (Agent, u64)> = HashMap::new();
    if !changed.is_empty() {
        for (key, entry) in &cache {
            for id in &entry.ids {
                owners.entry(*id).or_insert(*key);
            }
        }
    }
    for log in changed {
        let key = (log.agent, log.key);
        let taken = |id: u64| owners.get(&id).is_some_and(|owner| *owner != key);
        // A defect in a reader loses one log, never the scan.
        let read = catch_unwind(AssertUnwindSafe(|| read(log, clock, stop, &taken)));
        match read {
            Ok(Ok(Some(entry))) => {
                stats.read += 1;
                stats.bytes = stats.bytes.saturating_add(log.size);
                for id in &entry.ids {
                    owners.insert(*id, key);
                }
                cache.insert(key, entry);
            }
            Ok(Ok(None)) => return None,
            Ok(Err(_)) | Err(_) => stats.failed += 1,
        }
    }
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    if stats.read > 0
        && writable
        && let Some(path) = cache_path
        && let Err(e) = cache::save(path, &cache)
    {
        tracing::warn!(kind = ?e.kind(), "usage cache not saved");
    }
    Some(add_up(&cache, stats))
}

/// Whether the cache has `log` as it is on disk now.
fn is_current(cache: &Cache, log: &Log) -> bool {
    cache
        .get(&(log.agent, log.key))
        .is_some_and(|e| (e.size, e.modified, e.reading) == (log.size, log.modified, READING))
}

fn read(
    log: &Log,
    clock: &mut LocalClock,
    stop: &AtomicBool,
    taken: &dyn Fn(u64) -> bool,
) -> io::Result<Option<Entry>> {
    let r = BufReader::with_capacity(READ_BUFFER, File::open(&log.path)?);
    let (sums, ids, limits) = match log.agent {
        Agent::Claude => match claude::read(r, log.subagent, clock, stop, taken)? {
            Some((sums, ids)) => (sums, ids, Vec::new()),
            None => return Ok(None),
        },
        Agent::Codex => match codex::read(r, clock, stop)? {
            Some((sums, limits)) => (sums, Vec::new(), limits),
            None => return Ok(None),
        },
    };
    Ok(Some(Entry {
        size: log.size,
        modified: log.modified,
        reading: READING,
        sums,
        ids,
        limits,
    }))
}

fn add_up(cache: &Cache, stats: Stats) -> Usage {
    let mut rows: BTreeMap<(Agent, i32, u8, &str), Counts> = BTreeMap::new();
    let mut limits = Limits::default();
    for ((agent, _), entry) in cache {
        for (&(slot, model), counts) in &entry.sums.hours {
            let Some(model) = entry.sums.models.get(model) else {
                continue;
            };
            rows.entry((*agent, slot.day, slot.hour, model))
                .or_default()
                .add(counts);
        }
        for limit in &entry.limits {
            limits.add(limit.clone());
        }
    }
    let rows = rows
        .into_iter()
        .map(|((agent, day, hour, model), c)| Row {
            agent,
            model: model.to_owned(),
            day,
            hour,
            input: c.input,
            cached: c.cached,
            output: c.output,
            turns: c.turns,
            tasks: c.tasks,
            ms: c.ms,
            cost_nano: c.cost_nano,
            unpriced: c.unpriced,
        })
        .collect();
    Usage {
        rows,
        limits: limits.into_vec(),
        stats,
    }
}
