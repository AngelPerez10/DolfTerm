//! Claude Code transcripts: `<root>\projects\**\*.jsonl`.
//!
//! - A response takes one line per content block, each with the `usage` so far: it is counted
//!   once, by `message.id` and `requestId`, with the largest of each count.
//! - `input_tokens` leaves the cache out, unlike Codex.
//! - A task is something the user typed that got a response. What Claude Code itself injects as a
//!   user message (notices, command output, summaries) is not one.
//! - The log has no working time. It is estimated from the gaps between the user's message and
//!   the responses, each up to [`MAX_GAP_MS`] (a permission prompt can wait all night).
//! - A subagent spends tokens, but its tasks and its time are part of the main conversation's.

mod log;

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::io::{self, BufRead};
use std::sync::atomic::AtomicBool;

use crate::clock::{LocalClock, parse_iso_ms};
use crate::lines::{each_line, has};
use crate::prices::{Extras, Tokens};
use crate::stable_hash;
use crate::tally::{Sums, Tally};
use log::{Content, Line};

const MAX_GAP_MS: i64 = 10 * 60 * 1000;

/// The model of the messages Claude Code writes itself (errors, interruptions).
const SYNTHETIC: &str = "<synthetic>";

/// A response as its lines have told it so far.
struct Response {
    at_ms: i64,
    model: usize,
    tokens: Tokens,
    extras: Extras,
}

/// Whether a line whose first bytes are `head` can matter. Text inside a JSON string has its
/// quotes escaped, so these patterns only match real fields.
fn keep(head: &[u8]) -> bool {
    has(head, r#""role":"assistant""#)
        // Tool results can be megabytes and only say that the turn goes on.
        || !(has(head, r#""tool_use_id":"#) || has(head, r#""type":"tool_result""#))
}

/// Adds up one transcript and tells the hashes of the responses it counted. `subagent`: the whole
/// file is a subagent's. `taken`: whether another transcript counts the response with that hash.
///
/// # Errors
/// Any error of the reader. A line that is not a record is skipped.
pub(crate) fn read<R: BufRead>(
    r: R,
    subagent: bool,
    clock: &mut LocalClock,
    stop: &AtomicBool,
    taken: &dyn Fn(u64) -> bool,
) -> io::Result<Option<(Sums, Vec<u64>)>> {
    let mut tally = Tally::new(clock);
    let mut responses: HashMap<u64, Response> = HashMap::new();
    // The user's message waiting for its first response, and the last thing that happened.
    let mut asked = false;
    let mut last: Option<i64> = None;
    let mut anonymous = 0_u64;

    let whole = each_line(r, stop, keep, |line| {
        let Ok(line) = serde_json::from_slice::<Line<'_>>(line) else {
            return;
        };
        let Some(at_ms) = parse_iso_ms(&line.timestamp.0) else {
            return;
        };
        let side = subagent || line.sidechain.0;
        let m = &line.message;
        match &*m.role.0 {
            "user" if !side && m.content != Content::ToolResult => {
                match m.content {
                    Content::Typed if !line.meta.0 && !line.summary.0 => asked = true,
                    Content::Settled => asked = false,
                    // What the user asked before it still waits for its answer.
                    _ => {}
                }
                last = Some(at_ms);
            }
            "assistant" if !m.model.0.is_empty() && m.model.0 != SYNTHETIC => {
                // Without an id every line is its own response.
                let id = (!m.id.0.is_empty()).then(|| stable_hash(&[&m.id.0, &line.request.0]));
                if id.is_some_and(taken) {
                    // A copy: neither the response nor the question before it is this file's.
                    asked = false;
                    last = Some(at_ms);
                    return;
                }
                let model = tally.model(&m.model.0);
                if !side {
                    if let Some(gap) = last.map(|l| at_ms.saturating_sub(l)) {
                        let gap = u64::try_from(gap.min(MAX_GAP_MS)).unwrap_or(0);
                        tally.time(at_ms, model, gap);
                    }
                    last = Some(last.map_or(at_ms, |l| l.max(at_ms)));
                }
                let Some(usage) = &m.usage else {
                    return;
                };
                if !side && std::mem::take(&mut asked) {
                    tally.task(at_ms, model);
                }
                let id = id.unwrap_or_else(|| {
                    anonymous += 1;
                    stable_hash(&["", &anonymous.to_string()])
                });
                let (tokens, extras) = (usage.tokens(), usage.extras());
                match responses.entry(id) {
                    Entry::Occupied(mut e) => {
                        let seen = e.get_mut();
                        seen.tokens = seen.tokens.max(tokens);
                        seen.extras.searches = seen.extras.searches.max(extras.searches);
                    }
                    Entry::Vacant(e) => {
                        e.insert(Response {
                            at_ms,
                            model,
                            tokens,
                            extras,
                        });
                    }
                }
            }
            _ => {}
        }
    })?;
    if !whole {
        return Ok(None);
    }
    let mut ids: Vec<u64> = responses.keys().copied().collect();
    ids.sort_unstable();
    for r in responses.into_values() {
        tally.response(r.at_ms, r.model, r.tokens, r.extras);
    }
    Ok(Some((tally.finish(), ids)))
}

#[cfg(test)]
mod tests;
