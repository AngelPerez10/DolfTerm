//! Codex CLI rollouts: `<root>\sessions\**\rollout-*.jsonl` and `archived_sessions`.
//!
//! - `token_usage_record` has the usage of each response; its sum is Codex's own thread total.
//!   Older versions only write `token_count`, whose `last_token_usage` counts when the running
//!   total moved. The two are never added together.
//! - `input_tokens` includes the cache, unlike Claude Code.
//! - A forked thread opens with a copy of its parent's history, which the parent's file already
//!   counts. Ids are `UUIDv7`, so they sort by age: the fork's own turns start at the first one
//!   newer than the thread. Every line has the time it was written at, the copied ones too.
//! - `token_count` also has how much of the plan is spent ([`PlanLimit`]).

mod log;

use std::collections::HashSet;
use std::io::{self, BufRead};
use std::sync::atomic::AtomicBool;

use crate::clock::{LocalClock, parse_iso_ms};
use crate::limits::{Limits, MAX_LIMITS};
use crate::lines::{each_line, has};
use crate::prices::Extras;
use crate::tally::{Sums, Tally, model_name};
use crate::{Agent, PlanLimit, stable_hash};
use log::{Line, RateLimits, Usage};

/// Longest working time taken from a single task.
const MAX_TASK_MS: u64 = 24 * 3_600_000;

/// How Codex calls the limit of the whole plan, which older versions do not name; the others go
/// by the model they are for.
const PLAN: [&str; 2] = ["codex", ""];

/// Codex writes the copy of a fork at once, right after the first line, and the user takes longer
/// than this to ask for something.
const COPY_MS: i64 = 2000;

/// Whether `id` is a `UUIDv7`, the ids that sort by age.
fn is_uuid7(id: &str) -> bool {
    id.len() == 36 && id.as_bytes()[14] == b'7' && id.is_ascii()
}

/// Whether a line whose first bytes are `head` can matter: the conversation itself (tool output,
/// reasoning, messages) is nearly all of the file and is never read.
fn keep(head: &[u8]) -> bool {
    ![
        r#""type":"response_item""#,
        r#""type":"world_state""#,
        r#""type":"compacted""#,
        r#""type":"item_completed""#,
    ]
    .iter()
    .any(|t| has(head, t))
}

fn read_limits(r: &RateLimits<'_>, at_ms: i64, limits: &mut Limits) {
    for w in [&r.primary, &r.secondary].into_iter().flatten() {
        let percent = w.used_percent.0;
        let window_minutes = u32::try_from(w.window_minutes.count()).unwrap_or(0);
        let resets_at = i64::try_from(w.resets_at.count()).unwrap_or(0);
        if !(0.0..=1000.0).contains(&percent) || window_minutes == 0 || resets_at == 0 {
            continue;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let used_permille = (percent * 10.0).round() as u32;
        limits.add(PlanLimit {
            agent: Agent::Codex,
            model: (!PLAN.contains(&&*r.limit_id.0)).then(|| model_name(&r.limit_id.0)),
            window_minutes,
            used_permille,
            resets_at,
            started: true,
            seen_ms: at_ms,
        });
    }
}

/// The copy of the parent's history that a fork opens with.
struct Copy {
    /// The fork's own id.
    thread: String,
    started_ms: i64,
}

impl Copy {
    /// Whether the turn `id`, started at `at_ms`, is the first one of the fork's own.
    fn ends_at(&self, id: &str, at_ms: i64) -> bool {
        if is_uuid7(id) {
            *id > *self.thread
        } else {
            // Older versions number the turns.
            at_ms.saturating_sub(self.started_ms) > COPY_MS
        }
    }
}

/// Where the reading of one rollout is.
#[derive(Default)]
struct State {
    model: Option<usize>,
    /// While the copy is being read.
    copying: Option<Copy>,
    subagent: bool,
    has_records: bool,
    seen: HashSet<u64>,
    /// The last running total of `token_count`.
    total: Option<u64>,
    /// A task started and has no response yet.
    asked: bool,
}

/// Adds up one rollout.
///
/// # Errors
/// Any error of the reader. A line that is not a record is skipped.
pub(crate) fn read<R: BufRead>(
    r: R,
    clock: &mut LocalClock,
    stop: &AtomicBool,
) -> io::Result<Option<(Sums, Vec<PlanLimit>)>> {
    let mut tally = Tally::new(clock);
    let mut limits = Limits::default();
    let mut st = State::default();
    let whole = each_line(r, stop, keep, |line| {
        if let Ok(line) = serde_json::from_slice::<Line<'_>>(line)
            && let Some(at_ms) = parse_iso_ms(&line.timestamp.0)
        {
            record(&line, at_ms, &mut st, &mut tally, &mut limits);
        }
    })?;
    let mut limits = limits.into_vec();
    limits.truncate(MAX_LIMITS);
    Ok(whole.then(|| (tally.finish(), limits)))
}

fn record(line: &Line<'_>, at_ms: i64, st: &mut State, tally: &mut Tally<'_>, limits: &mut Limits) {
    let p = &line.payload;
    let event = (&*line.kind.0, &*p.kind.0);
    if let Some(copy) = &st.copying {
        if event == ("event_msg", "task_started") && copy.ends_at(&p.turn_id.0, at_ms) {
            st.copying = None;
        } else if line.kind.0 != "turn_context" && event != ("event_msg", "token_count") {
            // The copy still tells the model and the running total the fork goes on from.
            return;
        }
    }
    match event {
        ("session_meta", _) => {
            if !p.forked_from_id.0.is_empty() && is_uuid7(&p.id.0) {
                st.copying = Some(Copy {
                    thread: p.id.0.clone().into_owned(),
                    started_ms: at_ms,
                });
            }
            st.subagent |= p.source.0 || p.thread_source.0.contains("subagent");
            set_model(st, tally, &p.model.0);
        }
        ("turn_context", _) => set_model(st, tally, &p.model.0),
        ("token_usage_record", _) => {
            st.has_records = true;
            if !p.response_id.0.is_empty() && !st.seen.insert(stable_hash(&[&p.response_id.0])) {
                return;
            }
            if let Some(usage) = &p.usage {
                let own = (!p.model.0.is_empty()).then(|| tally.model(&p.model.0));
                response(st, tally, at_ms, own, usage);
            }
        }
        ("event_msg", "token_count") => {
            // The readings of a copy are old, whatever their time says.
            if let Some(r) = &p.rate_limits
                && st.copying.is_none()
            {
                read_limits(r, at_ms, limits);
            }
            let Some(info) = &p.info else {
                return;
            };
            let total = info
                .total_token_usage
                .as_ref()
                .map(|t| t.total_tokens.count());
            // The same total is written again and again.
            let moved = total.is_none() || total != st.total;
            st.total = total;
            if moved
                && !st.has_records
                && st.copying.is_none()
                && let Some(last) = &info.last_token_usage
            {
                response(st, tally, at_ms, None, last);
            }
        }
        ("event_msg", "task_started") => st.asked = true,
        ("event_msg", "task_complete" | "turn_aborted") => {
            st.asked = false;
            if !st.subagent {
                let model = current_model(st, tally);
                tally.time(at_ms, model, p.duration_ms.count().min(MAX_TASK_MS));
            }
        }
        _ => {}
    }
}

fn set_model(st: &mut State, tally: &mut Tally<'_>, raw: &str) {
    if !raw.is_empty() {
        st.model = Some(tally.model(raw));
    }
}

fn current_model(st: &State, tally: &mut Tally<'_>) -> usize {
    st.model.unwrap_or_else(|| tally.model(""))
}

fn response(
    st: &mut State,
    tally: &mut Tally<'_>,
    at_ms: i64,
    model: Option<usize>,
    usage: &Usage,
) {
    let model = model.unwrap_or_else(|| current_model(st, tally));
    if std::mem::take(&mut st.asked) && !st.subagent {
        tally.task(at_ms, model);
    }
    tally.response(at_ms, model, usage.tokens(), Extras::default());
}

#[cfg(test)]
mod tests;
