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

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::io::{self, BufRead};
use std::sync::atomic::AtomicBool;

use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, SeqAccess, Visitor};

use crate::clock::{LocalClock, parse_iso_ms};
use crate::lenient::{Flag, Num, Text};
use crate::lines::{each_line, has};
use crate::prices::{Extras, Tokens};
use crate::stable_hash;
use crate::tally::{Sums, Tally};

const MAX_GAP_MS: i64 = 10 * 60 * 1000;
/// The model of the messages Claude Code writes itself (errors, interruptions).
const SYNTHETIC: &str = "<synthetic>";

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(borrow, default)]
    timestamp: Text<'a>,
    #[serde(borrow, default, rename = "requestId")]
    request: Text<'a>,
    #[serde(default, rename = "isSidechain")]
    sidechain: Flag,
    #[serde(default, rename = "isMeta")]
    meta: Flag,
    #[serde(default, rename = "isCompactSummary")]
    summary: Flag,
    #[serde(borrow)]
    message: Message<'a>,
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow, default)]
    id: Text<'a>,
    #[serde(borrow, default)]
    model: Text<'a>,
    #[serde(borrow, default)]
    role: Text<'a>,
    #[serde(default)]
    usage: Option<Usage>,
    #[serde(default)]
    content: Content,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Usage {
    input_tokens: Num,
    output_tokens: Num,
    cache_read_input_tokens: Num,
    cache_creation_input_tokens: Num,
    cache_creation: Option<CacheCreation>,
    server_tool_use: Option<ServerTools>,
    speed: Word,
    inference_geo: Word,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CacheCreation {
    ephemeral_1h_input_tokens: Num,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ServerTools {
    web_search_requests: Num,
}

/// The two words of `usage` that change the price.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Word {
    #[default]
    Other,
    Fast,
    Us,
}

impl<'de> Deserialize<'de> for Word {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = Text::deserialize(d)?;
        Ok(match &*text.0 {
            "fast" => Word::Fast,
            "us" => Word::Us,
            _ => Word::Other,
        })
    }
}

impl Usage {
    fn tokens(&self) -> Tokens {
        let written = self.cache_creation_input_tokens.count();
        let long = self
            .cache_creation
            .as_ref()
            .map_or(0, |c| c.ephemeral_1h_input_tokens.count())
            .min(written);
        Tokens {
            fresh: self.input_tokens.count(),
            cache_read: self.cache_read_input_tokens.count(),
            cache_write: written - long,
            cache_write_long: long,
            output: self.output_tokens.count(),
        }
    }

    fn extras(&self) -> Extras {
        Extras {
            fast: self.speed == Word::Fast,
            us_only: self.inference_geo == Word::Us,
            searches: self
                .server_tool_use
                .as_ref()
                .map_or(0, |s| s.web_search_requests.count()),
        }
    }
}

/// What a message's content says about who wrote it. The text itself is never kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Content {
    /// Nothing the user typed: a notice, a command's output, an empty message.
    #[default]
    Injected,
    /// Results of the tools the agent used: the turn goes on.
    ToolResult,
    Typed,
}

/// Whether `text`, the start of a user message, was typed by the user.
fn is_typed(text: &str) -> bool {
    const INJECTED: [&str; 7] = [
        "<local-command",
        "<bash-",
        "<system-reminder>",
        "<task-notification",
        "<user-prompt-submit-hook",
        "[Request interrupted by user",
        "Caveat: ",
    ];
    let text = text.trim_start();
    !text.is_empty() && !INJECTED.iter().any(|p| text.starts_with(p))
}

impl<'de> Deserialize<'de> for Content {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Block<'a> {
            #[serde(borrow, default, rename = "type")]
            kind: Text<'a>,
            #[serde(borrow, default)]
            text: Text<'a>,
        }
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Content;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string or a list of blocks")
            }
            fn visit_str<E>(self, v: &str) -> Result<Content, E> {
                Ok(if is_typed(v) {
                    Content::Typed
                } else {
                    Content::Injected
                })
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Content, A::Error> {
                let mut content = Content::Injected;
                while let Some(block) = a.next_element::<Block<'_>>()? {
                    let this = match &*block.kind.0 {
                        "tool_result" => Content::ToolResult,
                        "text" if is_typed(&block.text.0) => Content::Typed,
                        "image" | "document" => Content::Typed,
                        _ => Content::Injected,
                    };
                    if content != Content::ToolResult && this != Content::Injected {
                        content = this;
                    }
                }
                Ok(content)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Content, A::Error> {
                use serde::de::IgnoredAny;
                while a.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(Content::Injected)
            }
            fn visit_unit<E>(self) -> Result<Content, E> {
                Ok(Content::Injected)
            }
        }
        d.deserialize_any(V)
    }
}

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
            "user" if !side => match m.content {
                Content::ToolResult => {}
                content => {
                    asked = content == Content::Typed && !line.meta.0 && !line.summary.0;
                    last = Some(at_ms);
                }
            },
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
mod tests {
    use super::*;
    use crate::tally::Counts;

    const NOW: i64 = 1_798_480_436_045; // 2026-12-28T17:53:56.045Z

    fn sums(lines: &[String], subagent: bool) -> Sums {
        let text = lines.join("\n");
        let mut clock = LocalClock::with_offset(NOW, |_| Some(0));
        let stop = AtomicBool::new(false);
        let read = read(text.as_bytes(), subagent, &mut clock, &stop, &|_| false);
        read.unwrap().unwrap().0
    }

    fn total(s: &Sums) -> Counts {
        let mut t = Counts::default();
        for c in s.hours.values() {
            t.add(c);
        }
        t
    }

    /// The shape of a real line: the fields and their order, with made-up values.
    fn assistant(time: &str, id: &str, block: &str, output: u64) -> String {
        format!(
            r#"{{"parentUuid":"u","isSidechain":false,"message":{{"model":"claude-opus-5-6","id":"{id}","type":"message","role":"assistant","content":[{block}],"stop_reason":null,"usage":{{"input_tokens":2,"cache_creation_input_tokens":300,"cache_read_input_tokens":7000,"output_tokens":{output},"output_tokens_details":{{"thinking_tokens":1}},"server_tool_use":{{"web_search_requests":0}},"service_tier":"standard","cache_creation":{{"ephemeral_1h_input_tokens":100,"ephemeral_5m_input_tokens":200}},"inference_geo":"global","speed":"standard"}}}},"requestId":"req_{id}","type":"assistant","uuid":"x","timestamp":"2026-12-28T{time}Z","sessionId":"s"}}"#
        )
    }

    fn user(time: &str, content: &str) -> String {
        format!(
            r#"{{"parentUuid":null,"isSidechain":false,"type":"user","message":{{"role":"user","content":{content}}},"uuid":"y","timestamp":"2026-12-28T{time}Z","sessionId":"s"}}"#
        )
    }

    const TEXT: &str = r#"{"type":"text","text":"hi"}"#;
    const TOOL: &str = r#"{"type":"tool_use","id":"t","name":"Bash","input":{"role":"user"}}"#;

    #[test]
    fn a_response_in_several_lines_counts_once_with_its_largest_usage() {
        let s = sums(
            &[
                user("10:00:00.000", r#""do it""#),
                assistant("10:00:05.000", "a", TEXT, 10),
                assistant("10:00:06.000", "a", TOOL, 90),
                assistant("10:00:06.500", "a", TOOL, 50),
            ],
            false,
        );
        assert_eq!(s.models, ["claude-opus-5-6"]);
        let t = total(&s);
        assert_eq!((t.turns, t.tasks), (1, 1));
        assert_eq!((t.input, t.cached, t.output), (7302, 7000, 90));
        assert_eq!(t.ms, 6500);
        // 2 at 4, 7000 at 0.20, 200 at 5, 100 at 8 and 90 at 20 USD per million.
        assert_eq!(
            t.cost_nano,
            2 * 4000 + 7000 * 200 + 200 * 5000 + 100 * 8000 + 90 * 20_000
        );
        assert_eq!(t.unpriced, 0);
    }

    #[test]
    fn tool_results_continue_the_task_and_notices_start_none() {
        let result = r#"[{"tool_use_id":"t","type":"tool_result","content":"out"}]"#;
        let notice = r#""<task-notification>done</task-notification>""#;
        let s = sums(
            &[
                user("10:00:00.000", r#"[{"type":"text","text":"go"}]"#),
                assistant("10:00:01.000", "a", TOOL, 1),
                user("10:00:30.000", result),
                assistant("10:00:31.000", "b", TEXT, 1),
                // Two hours later a background task reports: no task, and no idle time.
                user("12:00:00.000", notice),
                assistant("12:00:02.000", "c", TEXT, 1),
                // Typed, but never answered.
                user("13:00:00.000", r#""hello?""#),
            ],
            false,
        );
        let t = total(&s);
        assert_eq!((t.turns, t.tasks, t.ms), (3, 1, 33_000));
        assert_eq!(s.hours.len(), 2, "10 h and 12 h");
    }

    #[test]
    fn a_gap_counts_up_to_ten_minutes() {
        let s = sums(
            &[
                user("08:00:00.000", r#""go""#),
                assistant("08:00:01.000", "a", TOOL, 1),
                assistant("11:00:00.000", "b", TEXT, 1),
            ],
            false,
        );
        assert_eq!(total(&s).ms, 1000 + 600_000);
    }

    #[test]
    fn meta_messages_and_summaries_are_not_tasks() {
        let meta = user("10:00:00.000", r#""typed?""#).replacen('{', r#"{"isMeta":true,"#, 1);
        let summary =
            user("10:01:00.000", r#""sum""#).replacen('{', r#"{"isCompactSummary":true,"#, 1);
        let s = sums(
            &[
                meta,
                assistant("10:00:01.000", "a", TEXT, 1),
                summary,
                assistant("10:01:01.000", "b", TEXT, 1),
            ],
            false,
        );
        assert_eq!((total(&s).tasks, total(&s).turns), (0, 2));
    }

    #[test]
    fn subagents_spend_tokens_only() {
        let lines = [
            user("10:00:00.000", r#""go""#),
            assistant("10:00:09.000", "a", TEXT, 5),
        ];
        let side: Vec<String> = lines
            .iter()
            .map(|l| l.replace(r#""isSidechain":false"#, r#""isSidechain":true"#))
            .collect();
        for s in [sums(&lines, true), sums(&side, false)] {
            let t = total(&s);
            assert_eq!((t.turns, t.tasks, t.ms, t.output), (1, 0, 0, 5));
        }
    }

    #[test]
    fn synthetic_messages_and_unknown_models() {
        let line = assistant("10:00:00.000", "a", TEXT, 5);
        let s = sums(&[line.replace("claude-opus-5-6", "<synthetic>")], false);
        assert_eq!(total(&s), Counts::default());
        let s = sums(&[line.replace("claude-opus-5-6", "claude-next-9")], false);
        let t = total(&s);
        assert_eq!((t.output, t.cost_nano, t.unpriced), (5, 0, 1));
        assert_eq!(s.models, ["claude-next-9"]);
    }

    #[test]
    fn broken_lines_are_skipped() {
        let good = assistant("10:00:00.000", "a", TEXT, 5);
        let cut = good[..good.len() / 2].to_owned();
        let no_time = good.replace("2026-12-28T10:00:00.000Z", "yesterday");
        let odd = r#"{"message":"a string","timestamp":"2026-12-28T10:00:00.000Z"}"#.to_owned();
        let nulls = good
            .replace(r#""output_tokens":5"#, r#""output_tokens":null"#)
            .replace("req_a", "req_b");
        let s = sums(
            &[
                cut.clone(),
                "null".into(),
                "[1".into(),
                odd,
                no_time,
                good,
                nulls,
                cut,
            ],
            false,
        );
        let t = total(&s);
        assert_eq!((t.turns, t.output, t.input), (2, 5, 2 * 7302));
    }

    #[test]
    fn fast_mode_and_us_inference_change_the_price() {
        let line = assistant("10:00:00.000", "a", TEXT, 100);
        let base = total(&sums(std::slice::from_ref(&line), false)).cost_nano;
        let fast = line.replace(r#""speed":"standard""#, r#""speed":"fast""#);
        assert_eq!(total(&sums(&[fast], false)).cost_nano, base * 2);
        let us = line.replace(r#""inference_geo":"global""#, r#""inference_geo":"us""#);
        assert_eq!(total(&sums(&[us], false)).cost_nano, base * 11 / 10);
    }
}
