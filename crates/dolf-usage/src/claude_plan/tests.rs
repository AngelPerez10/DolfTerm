use serde_json::json;

use super::*;

/// 2027-01-15 08:00:00 UTC.
const NOW: i64 = 1_800_000_000;
const IN_5_MIN: &str = "2027-01-15T08:05:00+00:00";
const IN_4_DAYS: &str = "2027-01-19T08:00:00Z";

/// What Claude Code writes, with these `limits`.
fn said(limits: &Value) -> Vec<u8> {
    let lines = [
        json!({"type":"system","subtype":"init","cwd":"private"}),
        json!({"type":"assistant","message":{"content":[{"type":"text","text":"private"}]},
            "usage_report":{"session":{"total_cost_usd":0},"rate_limits":{"limits":limits}}}),
        json!({"type":"result","num_turns":0,"result":"private"}),
    ];
    lines.map(|l| l.to_string()).join("\n").into_bytes()
}

fn both() -> Vec<u8> {
    said(&json!([
        {"kind":"session","percent":35.55,"resets_at":IN_5_MIN,"scope":null},
        {"kind":"weekly_all","percent":91,"resets_at":IN_4_DAYS},
        {"kind":"weekly_scoped","percent":12,"resets_at":IN_4_DAYS,"scope":{"model":"private"}},
    ]))
}

#[test]
fn only_the_two_windows_of_the_plan_are_kept_and_each_expires() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    assert_eq!(keep(&both(), dir, NOW).unwrap(), Answer::Limits);
    let file = fs::read_to_string(dir.join(CACHE)).unwrap();
    assert!(!file.contains("private") && file.len() < 200, "{file}");
    let first = limits(dir, NOW);
    let shown: Vec<_> = first
        .iter()
        .map(|l| (l.window_minutes, l.used_permille, l.resets_at, l.started))
        .collect();
    assert_eq!(
        shown,
        [
            (300, 356, NOW + 300, true),
            (10_080, 910, NOW + 4 * 86_400, true)
        ]
    );
    assert_eq!(first[0].agent, Agent::Claude);
    assert_eq!(first[1].seen_ms, NOW * 1000);
    assert_eq!(limits(dir, NOW + 299), first);
    assert_eq!(limits(dir, NOW + 300), first[1..]);
    assert_eq!(limits(dir, NOW + 4 * 86_400), []);
}

/// Between two tasks there may be no window of 5 hours: nothing is spent, and that is said.
#[test]
fn a_window_that_has_not_started_is_zero_for_at_least_its_length() {
    let dir = tempfile::tempdir().unwrap();
    let output = said(&json!([
        {"kind":"session","percent":0,"resets_at":null},
        {"kind":"weekly_all","percent":3,"resets_at":null},
    ]));
    assert_eq!(keep(&output, dir.path(), NOW).unwrap(), Answer::Limits);
    let all = limits(dir.path(), NOW);
    assert_eq!(
        all.len(),
        1,
        "something spent with no end is not understood"
    );
    assert_eq!((all[0].used_permille, all[0].started), (0, false));
    assert_eq!(limits(dir.path(), NOW + 299 * 60).len(), 1);
    assert_eq!(limits(dir.path(), NOW + 300 * 60), []);
}

#[test]
fn what_is_not_understood_says_nothing_and_keeps_what_was_there() {
    let dir = tempfile::tempdir().unwrap();
    keep(&both(), dir.path(), NOW).unwrap();
    let before = limits(dir.path(), NOW);
    let wrong = [
        json!(null),
        json!("text"),
        json!([]),
        json!([7, {"kind":"session"}]),
        json!([{"kind":"session","percent":-1,"resets_at":IN_5_MIN}]),
        json!([{"kind":"session","percent":"60","resets_at":IN_5_MIN}]),
        json!([{"kind":"session","percent":60,"resets_at":"tomorrow"}]),
        // Already over, and longer than the window.
        json!([{"kind":"session","percent":60,"resets_at":"2027-01-15T08:00:00Z"}]),
        json!([{"kind":"session","percent":60,"resets_at":IN_4_DAYS}]),
    ];
    let mut outputs: Vec<Vec<u8>> = wrong.iter().map(said).collect();
    outputs.push(Vec::new());
    outputs.push(b"Not logged in\n{\"usage_report\":[1,{}]}\n{\"usage_report\"".to_vec());
    for output in outputs {
        let text = String::from_utf8_lossy(&output).into_owned();
        let answer = keep(&output, dir.path(), NOW).unwrap();
        assert_eq!(answer, Answer::Nothing, "{text}");
        assert_eq!(limits(dir.path(), NOW), before, "{text}");
    }
    assert!(keep(&both(), Path::new(r"\\host\share"), NOW).is_err());
}

#[test]
fn a_broken_window_does_not_hide_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let output = said(&json!([
        {"kind":"session","percent":false,"resets_at":IN_5_MIN},
        {"kind":"weekly_all","percent":0,"resets_at":IN_4_DAYS},
    ]));
    assert_eq!(keep(&output, dir.path(), NOW).unwrap(), Answer::Limits);
    let all = limits(dir.path(), NOW);
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].window_minutes, all[0].used_permille), (10_080, 0));
}

/// A version that does not know the command gives it to the model.
#[test]
fn a_turn_of_the_model_is_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let output = br#"{"type":"assistant","message":{}}
{"type":"result","num_turns":1}"#;
    assert_eq!(keep(output, dir.path(), NOW).unwrap(), Answer::Task);
    assert_eq!(limits(dir.path(), NOW), []);
}

#[test]
fn the_file_is_not_trusted() {
    let dir = tempfile::tempdir().unwrap();
    for value in [
        r#"{"seen":1800000000,"five_hour":{"used_permille":1001,"resets_at":1800000900}}"#,
        r#"{"seen":1800000000,"five_hour":{"used_permille":500,"resets_at":1804000000}}"#,
        r#"{"seen":1800000000,"five_hour":{"used_permille":500,"resets_at":null}}"#,
        r#"{"seen":1840000000,"seven_day":{"used_permille":10,"resets_at":1800000900}}"#,
        r#"{"seen":9223372036854775807,"five_hour":{"used_permille":0,"resets_at":null}}"#,
        "invalid",
        &"x".repeat(2048),
    ] {
        fs::write(dir.path().join(CACHE), value).unwrap();
        assert_eq!(limits(dir.path(), NOW), [], "{value}");
    }
}

#[test]
fn a_window_that_was_exceeded_is_spent() {
    for percent in [100.0, 100.4, 103.0, 1e300] {
        let dir = tempfile::tempdir().unwrap();
        let output = said(&json!([{"kind":"session","percent":percent,"resets_at":IN_5_MIN}]));
        assert_eq!(keep(&output, dir.path(), NOW).unwrap(), Answer::Limits);
        assert_eq!(limits(dir.path(), NOW)[0].used_permille, 1000, "{percent}");
    }
}
