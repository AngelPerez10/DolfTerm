use super::*;

const NOW: i64 = 1_800_000_000;
const EXAMPLE: &[u8] = br#"{
  "session_id":"must-not-be-persisted",
  "workspace":{"current_dir":"private"},
  "rate_limits":{
     "five_hour":{"used_percentage":35.55,"resets_at":1800000300,"unknown":"private"},
     "seven_day":{"used_percentage":91,"resets_at":1800400000},
     "spend_limit":{"used_percentage":88,"resets_at":1800000123}
  }
}"#;

#[test]
fn limits_are_numeric_bounded_and_independently_expire() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    receive(EXAMPLE, dir, NOW).unwrap();
    let file = fs::read_to_string(dir.join(CACHE)).unwrap();
    assert!(!file.contains("private") && !file.contains("must-not") && !file.contains("workspace"));
    assert!(!file.contains("spend") && !file.contains("session"));
    assert!(file.len() < 200);
    let first = limits(dir, NOW);
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].agent, Agent::Claude);
    assert_eq!(first[0].used_permille, 356);
    assert_eq!(first[0].window_minutes, 300);
    assert_eq!(first[1].window_minutes, 10_080);
    assert_eq!(first[1].used_permille, 910);
    assert_eq!(first[1].seen_ms, NOW * 1000);
    assert_eq!(limits(dir, NOW + 300), first[1..]);
    assert_eq!(limits(dir, NOW + 400_000), []);
    receive(EXAMPLE, dir, NOW + 2).unwrap();
    assert_eq!(fs::read_to_string(dir.join(CACHE)).unwrap(), file);
}

#[test]
fn no_data_and_invalid_messages_do_not_produce_zero_usage() {
    let dir = tempfile::tempdir().unwrap();
    for text in [
        "{}",
        "not-json",
        r#"{"rate_limits":null}"#,
        r#"{"rate_limits":{"five_hour":{"used_percentage":-1,"resets_at":1800000001}}}"#,
        r#"{"rate_limits":{"five_hour":{"used_percentage":110,"resets_at":1800000001}}}"#,
        r#"{"rate_limits":{"five_hour":{"used_percentage":60,"resets_at":1800000000}}}"#,
        r#"{"rate_limits":{"five_hour":{"used_percentage":42,"resets_at":9223372036854775807}}}"#,
        r#"{"rate_limits":{"seven_day":{"used_percentage":"90","resets_at":1800000060}}}"#,
    ] {
        receive(text.as_bytes(), dir.path(), NOW).unwrap();
        assert!(!dir.path().join(CACHE).exists());
    }
    assert!(receive(io::repeat(32), dir.path(), NOW).is_err());
    assert!(receive(EXAMPLE, Path::new(r"\\host\share"), NOW).is_err());
}

#[test]
fn an_unavailable_window_does_not_hide_a_valid_zero() {
    let dir = tempfile::tempdir().unwrap();
    let input = r#"{"rate_limits":{"five_hour":false,"seven_day":{"used_percentage":0,"resets_at":1800000060}}}"#;
    receive(input.as_bytes(), dir.path(), NOW).unwrap();
    let actual = limits(dir.path(), NOW);
    assert_eq!(actual.len(), 1);
    assert_eq!(actual[0].used_permille, 0);
    assert_eq!(actual[0].window_minutes, 10_080);
}

#[test]
fn cache_is_untrusted_and_bounded_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    for value in [
        r#"{"seen":1800000000,"five_hour":{"used_permille":1001,"resets_at":1800000900}}"#,
        r#"{"seen":1800000000,"five_hour":{"used_permille":500,"resets_at":1804000000}}"#,
        r#"{"seen":1840000000,"seven_day":{"used_permille":10,"resets_at":1800000900}}"#,
        "invalid",
        &"x".repeat(2048),
    ] {
        fs::write(dir.path().join(CACHE), value).unwrap();
        assert_eq!(limits(dir.path(), NOW), []);
    }
}

#[test]
fn never_replace_a_configured_status_line_or_follow_project_configuration() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let project = home.join("dev").join("project");
    fs::create_dir_all(&project).unwrap();
    let eligible = || can_supply_status(&home, &project);
    assert!(eligible());
    let dir = home.join(".claude");
    fs::create_dir(&dir).unwrap();
    let settings = dir.join("settings.json");
    for data in [
        r#"{"statusLine":{"type":"command","command":"custom"}}"#,
        r#"{"statusLine":null}"#,
        r#"{"status\u004cine":{}}"#,
        "invalid-json",
    ] {
        fs::write(&settings, data).unwrap();
        assert!(!eligible());
        assert_eq!(fs::read_to_string(&settings).unwrap(), data);
    }
    fs::write(&settings, r#"{"theme":"dark"}"#).unwrap();
    assert!(eligible());
    let local = home.join("dev").join(".claude");
    fs::create_dir(&local).unwrap();
    fs::write(local.join("settings.local.json"), "{}").unwrap();
    assert!(!eligible());
    assert!(!can_supply_status(Path::new(r"\\host\share"), &project));
}
