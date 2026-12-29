use dolf_ui::views::usage::Provider;
use dolf_usage::Agent;
use dolf_usage::PlanLimit;
use dolf_usage::Row;
use dolf_usage::Usage;

use super::data::{provider, view_limit};
use super::*;

const NOW: i64 = 1_798_480_436_045; // Monday 2026-12-28, 17:53:56 UTC

fn clock() -> LocalClock {
    LocalClock::with_offset(NOW, |_| Some(-360))
}

fn today() -> i32 {
    i32::try_from(NOW / 86_400_000).unwrap()
}

fn row(agent: Agent, model: &str, day: i32) -> Row {
    Row {
        agent,
        model: model.to_owned(),
        day,
        hour: 11,
        input: 100,
        cached: 90,
        output: 5,
        turns: 2,
        tasks: 1,
        ms: 1000,
        cost_nano: 42,
        unpriced: 1,
    }
}

#[test]
fn rows_become_the_records_of_the_view() {
    let usage = Usage {
        rows: vec![
            row(Agent::Claude, "claude-opus-5-6", today()),
            row(Agent::Codex, "gpt-6.3-astra", today() - 9),
            row(Agent::Codex, "claude-opus-5-6", today() + 1),
            row(Agent::Codex, "gpt-6.3-astra", today() - 100_000),
        ],
        ..Usage::default()
    };
    let d = view_data(&usage, &mut clock());
    let names: Vec<&str> = d.agents.iter().map(|a| a.0.as_str()).collect();
    assert_eq!(names, ["Claude Code", "Codex CLI"]);
    assert_eq!(
        d.models,
        [
            ("claude-opus-5-6".to_owned(), Provider::Anthropic),
            ("gpt-6.3-astra".to_owned(), Provider::OpenAi)
        ]
    );
    let got: Vec<_> = d
        .records
        .iter()
        .map(|r| (r.days_ago, r.weekday, r.agent, r.model))
        .collect();
    // The future counts as today; what is too old to say how old is left out.
    assert_eq!(got, [(0, 0, 0, 0), (9, 5, 1, 1), (0, 1, 1, 0)]);
    let r = &d.records[0];
    assert_eq!(
        (r.input, r.cached_input, r.output, r.ms),
        (100, 90, 5, 1000)
    );
    assert_eq!((r.turns, r.tasks, r.cost_nano, r.unpriced), (2, 1, 42, 1));
}

#[test]
fn both_agents_are_listed_without_any_data() {
    assert_eq!(view_data(&Usage::default(), &mut clock()).agents.len(), 2);
}

#[test]
fn limits_are_told_in_local_time_until_they_reset() {
    let limit = |model: Option<&str>, window_minutes, resets_at| PlanLimit {
        agent: Agent::Codex,
        model: model.map(str::to_owned),
        window_minutes,
        used_permille: 20,
        resets_at,
        started: true,
        seen_ms: NOW,
    };
    let now = NOW / 1000;
    let shown = |l: PlanLimit| view_limit(&l, &mut clock()).map(|l| (l.window, l.resets));
    let some = |w: &str, r: &str| Some((w.to_owned(), r.to_owned()));
    // 17:53 UTC is 11:53 there.
    let soon = limit(None, 300, now + 3600);
    assert_eq!(shown(soon), some("5 hours", "12:53"));
    let week = limit(None, 10_080, now + 6 * 86_400);
    assert_eq!(shown(week), some("weekly", "Sun 3 Jan 11:53"));
    let other = limit(Some("gpt-6.3-astra"), 90, now + 60);
    assert_eq!(shown(other), some("90 min \u{b7} gpt-6.3-astra", "11:54"));
    assert_eq!(shown(limit(None, 300, now)), None);
    assert_eq!(shown(limit(None, 300, i64::MAX)), None);
}

#[test]
fn providers_go_by_the_name_of_the_model() {
    for (model, p) in [
        ("claude-haiku-5-5", Provider::Anthropic),
        ("gpt-5.1-codex-max", Provider::OpenAi),
        ("o3", Provider::OpenAi),
        ("gemini-3.8-flash", Provider::Google),
        ("other", Provider::Other),
        ("glm-5", Provider::Other),
    ] {
        assert_eq!(provider(model), p, "{model}");
    }
}

#[test]
fn one_reading_at_a_time_and_none_is_lost() {
    let logs = Logs {
        roots: Roots::default(),
        cache: None,
        claude: None,
    };
    let mut r = Reader::new(Some(logs));
    assert_eq!(r.source(), UsageSource::Reading);
    assert!(r.start().is_some());
    assert!(r.start().is_none() && r.start().is_none());
    assert!(r.finish(), "one more was asked for");
    assert!(r.start().is_some());
    assert!(!r.finish());

    let mut off = Reader::new(None);
    assert_eq!(off.source(), UsageSource::Off);
    assert!(off.start().is_none());
}

#[test]
fn the_users_logs_are_left_alone_when_they_must_be() {
    let on = Config::default();
    let off = Config {
        agent_usage: false,
        ..Config::default()
    };
    assert!(logs(&off, &Options::default()).is_none());
    let dir = PathBuf::from(r"C:\t");
    let metrics = Options {
        metrics_dir: Some(dir.clone()),
        ..Options::default()
    };
    assert!(logs(&on, &metrics).is_none());
    let fixture = Options {
        dev_usage_fixture: true,
        ..Options::default()
    };
    assert!(logs(&on, &fixture).is_none());
    let host = Options {
        test_host_dir: Some(dir.clone()),
        ..Options::default()
    };
    let state = Options {
        test_state_dir: Some(dir.clone()),
        ..Options::default()
    };
    for options in [host, state] {
        let logs = logs(&on, &options).unwrap();
        assert_eq!(logs.roots, Roots::new(&dir.join("home"), None, None));
        assert_eq!(logs.cache, Some(dir.join("usage.json")));
        assert!(logs.claude.is_none(), "the real one is never asked");
    }
}

#[test]
fn meter_reads_are_event_driven_and_reused_between_hovers() {
    let mut reader = Reader::new(Some(Logs {
        roots: Roots::default(),
        cache: None,
        claude: None,
    }));
    assert!(reader.stale(Instant::now()));
    assert!(reader.start().is_some());
    let now = Instant::now();
    assert!(!reader.stale(now + Duration::from_secs(90)));
    assert!(!reader.finish());
    assert!(!reader.stale(now));
    assert!(reader.stale(now + Duration::from_secs(16)));
}

#[test]
fn meters_drop_expired_data_even_if_the_window_was_idle() {
    use dolf_render::LogoId;
    let now = NOW / 1000;
    let limit = |agent, window_minutes, resets_at, used_permille| PlanLimit {
        agent,
        model: None,
        window_minutes,
        used_permille,
        resets_at,
        started: true,
        seen_ms: NOW,
    };
    let usage = Usage {
        limits: vec![
            limit(Agent::Codex, 300, now + 300, 124),
            limit(Agent::Codex, 10_080, now + 1200, 111),
            limit(Agent::Claude, 300, now + 60, 602),
        ],
        ..Usage::default()
    };
    let d = view_data(&usage, &mut clock());
    let meters = data::meters(&usage, &d, "14:05", Vec::new(), &mut clock());
    assert_eq!(
        meters.primary(LogoId::Claude, now).unwrap().used_permille,
        602
    );
    assert_eq!(meters.primary(LogoId::Claude, now + 60), None);
    assert_eq!(
        meters
            .primary(LogoId::OpenAi, now + 301)
            .unwrap()
            .used_permille,
        111
    );
    assert_eq!(meters.primary(LogoId::OpenAi, now + 1200), None);
}

#[test]
fn fixture_logos_use_samples_and_never_open_user_files() {
    use dolf_render::LogoId;
    let options = Options {
        dev_usage_fixture: true,
        ..Options::default()
    };
    let mut reader = Reader::for_window(&Config::default(), &options);
    assert!(reader.start().is_none());
    assert_eq!(
        reader
            .meters
            .primary(LogoId::Claude, 0)
            .unwrap()
            .used_permille,
        640
    );
    assert_eq!(
        reader
            .meters
            .primary(LogoId::OpenAi, 0)
            .unwrap()
            .used_permille,
        920
    );
}

#[test]
fn the_limits_of_claude_reach_both_the_sidebar_and_the_full_view() {
    let dir = tempfile::tempdir().unwrap();
    let logs = Logs {
        roots: Roots::default(),
        cache: Some(dir.path().join("usage.json")),
        claude: None,
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let now = i64::try_from(now).unwrap();
    let quota = serde_json::json!({
        "seen": now,
        "five_hour": {"used_permille": 527, "resets_at": now + 600},
        "seven_day": {"used_permille": 0, "resets_at": null},
    });
    std::fs::write(dir.path().join("claude-quota.json"), quota.to_string()).unwrap();
    let reading = read(&logs, &AtomicBool::new(false));
    let claude = dolf_render::LogoId::Claude;
    assert_eq!(reading.data.limits.len(), 2);
    assert_eq!(reading.data.limits[0].used_permille, 527);
    assert_eq!(reading.data.limits[1].resets, "", "it has not started");
    assert_eq!(
        reading.meters.primary(claude, now),
        reading.data.limits.first()
    );
    // Over, only the other one is left.
    assert_eq!(
        reading.meters.primary(claude, now + 600),
        reading.data.limits.last()
    );
}

/// The limits may be older than the logs: Claude Code could not be asked since then.
#[test]
fn the_card_says_when_its_limits_were_read() {
    use dolf_render::LogoId;
    let two_days = 48 * 3_600_000;
    let read = |agent, seen_ms| PlanLimit {
        agent,
        model: None,
        window_minutes: 10_080,
        used_permille: 111,
        resets_at: NOW / 1000 + 1200,
        started: true,
        seen_ms,
    };
    let usage = Usage {
        limits: vec![read(Agent::Claude, NOW - two_days), read(Agent::Codex, NOW)],
        ..Usage::default()
    };
    let data = view_data(&usage, &mut clock());
    let meters = data::meters(&usage, &data, "the logs", Vec::new(), &mut clock());
    let today = data::time(clock().local(NOW));
    assert_eq!(
        meters.seen(LogoId::OpenAi),
        Some(&*format!("Updated {today}"))
    );
    let old = meters.seen(LogoId::Claude).unwrap();
    assert!(
        old.ends_with(&today) && old.split(' ').count() == 5,
        "{old}"
    );
}
