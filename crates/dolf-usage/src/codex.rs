//! Codex CLI rollouts: `<root>\sessions\**\rollout-*.jsonl` and `archived_sessions`.
//!
//! - `token_usage_record` has the usage of each response; its sum is Codex's own thread total.
//!   Older versions only write `token_count`, whose `last_token_usage` counts when the running
//!   total moved. The two are never added together.
//! - `input_tokens` includes the cache, unlike Claude Code.
//! - A forked thread opens with a copy of its parent's history, which the parent's file already
//!   counts. Ids are `UUIDv7`, so they sort by age: the fork's own turns start at the first one
//!   newer than the thread.
//! - `token_count` also has how much of the plan is spent ([`PlanLimit`]).

use std::collections::HashSet;
use std::fmt;
use std::io::{self, BufRead};
use std::sync::atomic::AtomicBool;

use serde::Deserialize;
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};

use crate::clock::{LocalClock, parse_iso_ms};
use crate::lenient::{Num, Text};
use crate::lines::{each_line, has};
use crate::prices::{Extras, Tokens};
use crate::tally::{Sums, Tally, model_name};
use crate::{Agent, PlanLimit, stable_hash};

/// Longest working time taken from a single task.
const MAX_TASK_MS: u64 = 24 * 3_600_000;
/// Most limits kept from one file (Codex has one, sometimes one more for a model).
const MAX_LIMITS: usize = 4;

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(borrow, default)]
    timestamp: Text<'a>,
    #[serde(borrow, default, rename = "type")]
    kind: Text<'a>,
    #[serde(borrow, default)]
    payload: Payload<'a>,
}

/// The fields used of every kind of payload.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Payload<'a> {
    #[serde(borrow, rename = "type")]
    kind: Text<'a>,
    #[serde(borrow)]
    id: Text<'a>,
    #[serde(borrow)]
    forked_from_id: Text<'a>,
    #[serde(borrow)]
    thread_source: Text<'a>,
    source: IsObject,
    #[serde(borrow)]
    model: Text<'a>,
    #[serde(borrow)]
    turn_id: Text<'a>,
    #[serde(borrow)]
    response_id: Text<'a>,
    usage: Option<Usage>,
    info: Option<Info>,
    #[serde(borrow)]
    rate_limits: Option<RateLimits<'a>>,
    duration_ms: Num,
}

/// Whether the value is an object: `source` is a word for the user's threads and
/// `{"subagent": …}` for the others.
#[derive(Default)]
struct IsObject(bool);

impl<'de> Deserialize<'de> for IsObject {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = IsObject;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a word or an object")
            }
            fn visit_str<E>(self, _: &str) -> Result<IsObject, E> {
                Ok(IsObject(false))
            }
            fn visit_unit<E>(self) -> Result<IsObject, E> {
                Ok(IsObject(false))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<IsObject, A::Error> {
                while a.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(IsObject(true))
            }
        }
        d.deserialize_any(V)
    }
}

// The names are Codex's.
#[allow(clippy::struct_field_names)]
#[derive(Deserialize, Default)]
#[serde(default)]
struct Usage {
    input_tokens: Num,
    cached_input_tokens: Num,
    cache_write_input_tokens: Num,
    output_tokens: Num,
    total_tokens: Num,
}

impl Usage {
    fn tokens(&self) -> Tokens {
        let input = self.input_tokens.count();
        let cache_read = self.cached_input_tokens.count().min(input);
        let cache_write = self
            .cache_write_input_tokens
            .count()
            .min(input - cache_read);
        Tokens {
            fresh: input - cache_read - cache_write,
            cache_read,
            cache_write,
            cache_write_long: 0,
            output: self.output_tokens.count(),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Info {
    total_token_usage: Option<Usage>,
    last_token_usage: Option<Usage>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RateLimits<'a> {
    #[serde(borrow)]
    limit_id: Text<'a>,
    primary: Option<Window>,
    secondary: Option<Window>,
}

#[allow(clippy::struct_field_names)]
#[derive(Deserialize, Default)]
#[serde(default)]
struct Window {
    used_percent: Num,
    window_minutes: Num,
    resets_at: Num,
}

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

/// Keeps the newest reading of each window.
pub(crate) fn merge_limit(limits: &mut Vec<PlanLimit>, new: PlanLimit) {
    let window = |l: &PlanLimit| (l.agent, l.window_minutes);
    match limits
        .iter()
        .position(|l| window(l) == window(&new) && l.id == new.id)
    {
        Some(i) if limits[i].seen_ms <= new.seen_ms => limits[i] = new,
        Some(_) => {}
        None => limits.push(new),
    }
}

fn read_limits(r: &RateLimits<'_>, at_ms: i64, limits: &mut Vec<PlanLimit>) {
    for w in [&r.primary, &r.secondary].into_iter().flatten() {
        let percent = w.used_percent.0;
        let window_minutes = u32::try_from(w.window_minutes.count()).unwrap_or(0);
        let resets_at = i64::try_from(w.resets_at.count()).unwrap_or(0);
        if !(0.0..=1000.0).contains(&percent) || window_minutes == 0 || resets_at == 0 {
            continue;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let used_permille = (percent * 10.0).round() as u32;
        let limit = PlanLimit {
            agent: Agent::Codex,
            id: model_name(&r.limit_id.0),
            window_minutes,
            used_permille,
            resets_at,
            seen_ms: at_ms,
        };
        merge_limit(limits, limit);
        limits.truncate(MAX_LIMITS);
    }
}

/// Where the reading of one rollout is.
#[derive(Default)]
struct State {
    model: Option<usize>,
    /// The fork's own id while its copy of the parent's history is being read.
    copying: Option<String>,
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
    let mut limits = Vec::new();
    let mut st = State::default();
    let whole = each_line(r, stop, keep, |line| {
        if let Ok(line) = serde_json::from_slice::<Line<'_>>(line)
            && let Some(at_ms) = parse_iso_ms(&line.timestamp.0)
        {
            record(&line, at_ms, &mut st, &mut tally, &mut limits);
        }
    })?;
    Ok(whole.then(|| (tally.finish(), limits)))
}

fn record(
    line: &Line<'_>,
    at_ms: i64,
    st: &mut State,
    tally: &mut Tally<'_>,
    limits: &mut Vec<PlanLimit>,
) {
    let p = &line.payload;
    let event = (&*line.kind.0, &*p.kind.0);
    if let Some(own) = &st.copying {
        if event == ("event_msg", "task_started") && is_uuid7(&p.turn_id.0) && *p.turn_id.0 > **own
        {
            st.copying = None;
        } else if line.kind.0 != "turn_context" && event != ("event_msg", "token_count") {
            // The copy still tells the model and the running total the fork goes on from.
            return;
        }
    }
    match event {
        ("session_meta", _) => {
            if !p.forked_from_id.0.is_empty() && is_uuid7(&p.id.0) {
                st.copying = Some(p.id.0.clone().into_owned());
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
            if let Some(r) = &p.rate_limits {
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
mod tests {
    use super::*;
    use crate::tally::Counts;

    const NOW: i64 = 1_798_480_436_045; // 2026-12-28T17:53:56.045Z
    const THREAD: &str = "01a2ba63-0000-7000-8000-000000000001";
    const OLDER: &str = "01a2ba60-0000-7000-8000-000000000000";
    const NEWER: &str = "01a2ba70-0000-7000-8000-000000000002";

    fn parse(lines: &[String]) -> (Sums, Vec<PlanLimit>) {
        let text = lines.join("\n");
        let mut clock = LocalClock::with_offset(NOW, |_| Some(0));
        read(text.as_bytes(), &mut clock, &AtomicBool::new(false))
            .unwrap()
            .unwrap()
    }

    fn total(s: &Sums) -> Counts {
        let mut t = Counts::default();
        for c in s.hours.values() {
            t.add(c);
        }
        t
    }

    fn line(time: &str, kind: &str, payload: &str) -> String {
        format!(
            r#"{{"timestamp":"2026-12-28T{time}Z","ordinal":1,"type":"{kind}","payload":{payload}}}"#
        )
    }

    fn meta(extra: &str) -> String {
        line(
            "10:00:00.000",
            "session_meta",
            &format!(r#"{{"id":"{THREAD}","source":"cli","thread_source":"user"{extra}}}"#),
        )
    }

    fn context(model: &str) -> String {
        line(
            "10:00:00.100",
            "turn_context",
            &format!(r#"{{"turn_id":"{NEWER}","model":"{model}","summary":"auto"}}"#),
        )
    }

    fn started(time: &str, turn: &str) -> String {
        line(
            time,
            "event_msg",
            &format!(r#"{{"type":"task_started","turn_id":"{turn}","started_at":1}}"#),
        )
    }

    fn completed(time: &str, ms: u64) -> String {
        line(
            time,
            "event_msg",
            &format!(r#"{{"type":"task_complete","turn_id":"{NEWER}","duration_ms":{ms}}}"#),
        )
    }

    fn usage(input: u64, cached: u64, output: u64) -> String {
        format!(
            r#"{{"input_tokens":{input},"cached_input_tokens":{cached},"cache_write_input_tokens":0,"output_tokens":{output},"reasoning_output_tokens":0,"total_tokens":{}}}"#,
            input + output
        )
    }

    fn rec(time: &str, id: &str, u: &str) -> String {
        line(
            time,
            "token_usage_record",
            &format!(r#"{{"response_id":"{id}","model":"gpt-6.3-astra","usage":{u}}}"#),
        )
    }

    fn count(time: &str, total: u64, last: &str) -> String {
        line(
            time,
            "event_msg",
            &format!(
                r#"{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":{total}}},"last_token_usage":{last}}},"rate_limits":null}}"#
            ),
        )
    }

    #[test]
    fn records_win_over_the_totals_that_repeat_them() {
        let (s, _) = parse(&[
            meta(""),
            started("10:00:01.000", NEWER),
            context("gpt-6.3-astra"),
            rec("10:00:05.000", "r1", &usage(1000, 400, 20)),
            count("10:00:05.100", 1020, &usage(1000, 400, 20)),
            rec("10:00:09.000", "r2", &usage(2000, 1500, 30)),
            // The same response again.
            rec("10:00:09.100", "r2", &usage(2000, 1500, 30)),
            count("10:00:09.200", 3050, &usage(2000, 1500, 30)),
            completed("10:00:10.000", 9000),
        ]);
        let t = total(&s);
        assert_eq!((t.input, t.cached, t.output), (3000, 1900, 50));
        assert_eq!((t.turns, t.tasks, t.ms), (2, 1, 9000));
        assert_eq!(t.cost_nano, 1100 * 8000 + 1900 * 400 + 50 * 40_000);
        assert_eq!(s.models, ["gpt-6.3-astra"]);
    }

    #[test]
    fn older_rollouts_count_each_move_of_the_total() {
        let (s, _) = parse(&[
            meta(""),
            context("gpt-5"),
            started("10:00:01.000", NEWER),
            count("10:00:02.000", 110, &usage(100, 0, 10)),
            count("10:00:02.500", 110, &usage(100, 0, 10)),
            count("10:00:03.000", 230, &usage(110, 100, 10)),
        ]);
        let t = total(&s);
        assert_eq!((t.input, t.output, t.turns, t.tasks), (210, 20, 2, 1));
        assert_eq!(s.models, ["gpt-5"]);
    }

    #[test]
    fn a_fork_does_not_count_its_parents_history() {
        let (s, _) = parse(&[
            meta(&format!(r#","forked_from_id":"{OLDER}""#)),
            // The copy.
            meta(""),
            started("10:00:01.000", OLDER),
            context("gpt-6.3-astra"),
            rec("10:00:02.000", "old", &usage(5000, 0, 500)),
            count("10:00:02.100", 5500, &usage(5000, 0, 500)),
            completed("10:00:03.000", 2000),
            // Its own turns.
            started("10:10:00.000", NEWER),
            rec("10:10:02.000", "new", &usage(100, 0, 7)),
            completed("10:10:03.000", 3000),
        ]);
        let t = total(&s);
        assert_eq!((t.input, t.output, t.turns, t.tasks), (100, 7, 1, 1));
        assert_eq!(t.ms, 3000);
    }

    #[test]
    fn subagent_threads_spend_tokens_only() {
        for who in [
            r#"{"id":"x","source":{"subagent":"review"}}"#,
            r#"{"id":"x","source":"cli","thread_source":"subagent"}"#,
        ] {
            let (s, _) = parse(&[
                line("10:00:00.000", "session_meta", who),
                started("10:00:01.000", NEWER),
                rec("10:00:02.000", "r", &usage(10, 0, 1)),
                completed("10:00:03.000", 2000),
            ]);
            let t = total(&s);
            assert_eq!((t.turns, t.tasks, t.ms, t.output), (1, 0, 0, 1), "{who}");
        }
    }

    #[test]
    fn a_task_without_a_response_is_not_counted() {
        let (s, _) = parse(&[
            meta(""),
            started("10:00:01.000", NEWER),
            line(
                "10:00:02.000",
                "event_msg",
                r#"{"type":"turn_aborted","duration_ms":1000}"#,
            ),
            started("10:00:05.000", NEWER),
            rec("10:00:06.000", "r", &usage(10, 0, 1)),
        ]);
        assert_eq!(total(&s).tasks, 1);
    }

    #[test]
    fn the_newest_reading_of_each_limit_is_kept() {
        let limits = |time: &str, primary: &str, secondary: &str| {
            line(
                time,
                "event_msg",
                &format!(
                    r#"{{"type":"token_count","info":null,"rate_limits":{{"limit_id":"codex","primary":{primary},"secondary":{secondary},"plan_type":"pro"}}}}"#
                ),
            )
        };
        let (_, l) = parse(&[
            limits(
                "10:00:00.000",
                r#"{"used_percent":2.0,"window_minutes":300,"resets_at":1799000000}"#,
                r#"{"used_percent":40.26,"window_minutes":10080,"resets_at":1799000000}"#,
            ),
            limits(
                "10:05:00.000",
                r#"{"used_percent":7.5,"window_minutes":300,"resets_at":1799000000}"#,
                "null",
            ),
            limits("10:06:00.000", r#"{"used_percent":null}"#, "null"),
        ]);
        let got: Vec<(u32, u32)> = l
            .iter()
            .map(|l| (l.window_minutes, l.used_permille))
            .collect();
        assert_eq!(got, [(300, 75), (10_080, 403)]);
        assert!(l.iter().all(|l| l.id == "codex" && l.agent == Agent::Codex));
    }

    #[test]
    fn the_conversation_is_never_parsed() {
        for kind in ["response_item", "world_state", "compacted"] {
            assert!(!keep(line("10:00:00.000", kind, "{}").as_bytes()));
        }
        let item = line("10:00:00.000", "event_msg", r#"{"type":"item_completed"}"#);
        assert!(!keep(item.as_bytes()));
        for kept in [meta(""), context("m"), rec("10:00:00.000", "r", "{}")] {
            assert!(keep(kept.as_bytes()), "{kept}");
        }
    }

    #[test]
    fn cached_never_exceeds_the_input() {
        let u = Usage {
            input_tokens: Num(10.0, 10),
            cached_input_tokens: Num(50.0, 50),
            cache_write_input_tokens: Num(9.0, 9),
            ..Usage::default()
        };
        assert_eq!(u.tokens().input(), 10);
        assert_eq!(u.tokens().cache_read, 10);
    }
}
