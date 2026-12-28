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
    let summary = user("10:01:00.000", r#""sum""#).replacen('{', r#"{"isCompactSummary":true,"#, 1);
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

#[test]
fn what_is_injected_before_the_answer_does_not_undo_the_task() {
    let typed = || user("10:00:00.000", r#""look at this""#);
    let flagged =
        |flag: &str| user("10:00:00.100", r#""more""#).replacen('{', &format!("{{{flag}:true,"), 1);
    let answer = || assistant("10:00:05.000", "a", TEXT, 1);
    for injected in [
        // The source of a pasted image, or the text of a skill.
        flagged(r#""isMeta""#),
        // The conversation was summarised to make room for the answer.
        flagged(r#""isCompactSummary""#),
        user("10:00:00.100", r#""<system-reminder>x""#),
    ] {
        let s = sums(&[typed(), injected.clone(), answer()], false);
        assert_eq!(total(&s).tasks, 1, "{injected}");
    }
    // Nobody will answer these: the answer that comes later is to something else.
    for closed in [
        r#""[Request interrupted by user]""#,
        r#""<local-command-stdout>ok</local-command-stdout>""#,
    ] {
        let notice = user("10:00:03.000", r#""<task-notification>done""#);
        let s = sums(
            &[typed(), user("10:00:01.000", closed), notice, answer()],
            false,
        );
        assert_eq!(total(&s).tasks, 0, "{closed}");
    }
}
