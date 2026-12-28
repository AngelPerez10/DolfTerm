use super::*;
use crate::lenient::Num;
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
    assert!(
        l.iter()
            .all(|l| l.model.is_none() && l.agent == Agent::Codex)
    );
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

fn spent(time: &str, limit_id: &str, percent: f64) -> String {
    line(
        time,
        "event_msg",
        &format!(
            r#"{{"type":"token_count","info":null,"rate_limits":{{{limit_id}"primary":{{"used_percent":{percent:?},"window_minutes":300,"resets_at":1799000000}}}}}}"#
        ),
    )
}

#[test]
fn a_limit_without_a_name_is_the_plans() {
    for id in ["", r#""limit_id":null,"#, r#""limit_id":"codex","#] {
        let (_, l) = parse(&[spent("10:00:00.000", id, 40.0)]);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].model, None, "{id}");
    }
}

/// Codex stamps the lines of the copy with the time of the fork.
#[test]
fn a_fork_does_not_bring_back_old_limits() {
    let codex = r#""limit_id":"codex","#;
    let fork = [
        meta(&format!(r#","forked_from_id":"{OLDER}""#)),
        started("10:00:00.010", OLDER),
        spent("10:00:00.020", codex, 20.0),
    ];
    assert_eq!(parse(&fork).1, []);
    let mut went_on = fork.to_vec();
    went_on.push(started("10:05:00.000", NEWER));
    went_on.push(spent("10:05:09.000", codex, 66.0));
    let (_, l) = parse(&went_on);
    assert_eq!((l.len(), l[0].used_permille), (1, 660));
}

/// Older versions number the turns, which does not tell whose they are; the time does.
#[test]
fn a_fork_with_numbered_turns_counts_its_own() {
    for turn in ["1", ""] {
        let (s, _) = parse(&[
            meta(&format!(r#","forked_from_id":"{OLDER}""#)),
            started("10:00:00.010", turn),
            context("gpt-5"),
            count("10:00:00.020", 5500, &usage(5000, 0, 500)),
            completed("10:00:00.030", 2000),
            started("10:10:00.000", turn),
            count("10:10:02.000", 5607, &usage(100, 0, 7)),
            completed("10:10:03.000", 3000),
        ]);
        let t = total(&s);
        assert_eq!((t.input, t.output, t.turns, t.tasks), (100, 7, 1, 1));
        assert_eq!(t.ms, 3000);
    }
}
