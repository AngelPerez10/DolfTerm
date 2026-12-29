use super::*;

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 24 * 3600;

/// A weekly limit read at `at` that resets at `resets_at`.
fn weekly(agent: Agent, used_permille: u32, at: i64, resets_at: i64) -> PlanLimit {
    PlanLimit {
        agent,
        model: None,
        window_minutes: WEEK_MINUTES,
        used_permille,
        resets_at,
        started: true,
        seen_ms: at * 1000,
    }
}

#[test]
fn the_readings_of_a_window_are_kept_apart_for_each_agent() {
    let dir = tempfile::tempdir().unwrap();
    let ends = NOW + 4 * DAY;
    let claude = |used, at| weekly(Agent::Claude, used, at, ends);
    let _ = record(dir.path(), &[claude(100, NOW)], NOW);
    // Some seconds of difference are the same window.
    let codex = weekly(Agent::Codex, 40, NOW + DAY, ends);
    let next = PlanLimit {
        resets_at: ends + 2,
        ..claude(250, NOW + DAY)
    };
    let paces = record(dir.path(), &[next, codex], NOW + DAY);
    assert_eq!(paces.len(), 2);
    assert_eq!(paces[0].points, [(NOW, 100), (NOW + DAY, 250)]);
    assert_eq!(paces[0].resets_at - paces[0].starts_at, 7 * DAY);
    assert_eq!(paces[1].points, [(NOW + DAY, 40)]);
    // Without a reading of one, the other goes on and nothing is lost.
    let at = NOW + 2 * DAY;
    let paces = record(dir.path(), &[weekly(Agent::Codex, 60, at, ends)], at);
    assert_eq!(paces.len(), 1);
    assert_eq!(read(dir.path()).unwrap()[0].points.len(), 2);
}

#[test]
fn another_window_starts_again() {
    let dir = tempfile::tempdir().unwrap();
    let ends = NOW + DAY;
    let _ = record(dir.path(), &[weekly(Agent::Claude, 900, NOW, ends)], NOW);
    let at = ends + 60;
    let limit = weekly(Agent::Claude, 10, at, ends + 7 * DAY);
    let paces = record(dir.path(), &[limit], at);
    assert_eq!(paces[0].points, [(at, 10)]);
}

#[test]
fn a_week_of_readings_is_bounded_and_keeps_the_first_and_the_last() {
    let dir = tempfile::tempdir().unwrap();
    let starts = NOW;
    let mut last = Vec::new();
    for n in 0..500_u32 {
        let at = starts + i64::from(n) * 1200;
        let limit = weekly(Agent::Claude, n, at, starts + 7 * DAY);
        last = record(dir.path(), &[limit], at);
    }
    let points = &last[0].points;
    assert!(points.len() <= 340, "{}", points.len());
    assert_eq!(points[0], (starts, 0));
    assert_eq!(*points.last().unwrap(), (starts + 499 * 1200, 499));
    let gaps = points.windows(2).map(|w| w[1].0 - w[0].0);
    assert!(gaps.max().unwrap() <= BETWEEN + 1200);
}

#[test]
fn nothing_is_written_without_a_new_reading() {
    let dir = tempfile::tempdir().unwrap();
    let limit = weekly(Agent::Claude, 100, NOW, NOW + DAY);
    let first = record(dir.path(), std::slice::from_ref(&limit), NOW);
    let path = dir.path().join(FILE);
    let text = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    fs::write(&path, &text).unwrap();
    let written = fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(record(dir.path(), &[limit], NOW + 60), first);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), written);
}

#[test]
fn only_an_open_weekly_window_of_the_whole_plan_counts() {
    let dir = tempfile::tempdir().unwrap();
    let good = weekly(Agent::Claude, 100, NOW, NOW + DAY);
    let bad = [
        PlanLimit {
            model: Some("model-a".into()),
            ..good.clone()
        },
        PlanLimit {
            window_minutes: 300,
            ..good.clone()
        },
        PlanLimit {
            started: false,
            ..good.clone()
        },
        PlanLimit {
            resets_at: NOW,
            ..good.clone()
        },
        PlanLimit {
            resets_at: NOW + 8 * DAY,
            ..good.clone()
        },
        PlanLimit {
            seen_ms: (NOW + 3600) * 1000,
            ..good.clone()
        },
        PlanLimit {
            used_permille: MAX_PERMILLE + 1,
            ..good.clone()
        },
    ];
    for limit in bad {
        assert_eq!(record(dir.path(), std::slice::from_ref(&limit), NOW), []);
    }
    assert!(!dir.path().join(FILE).exists());
    assert_eq!(record(dir.path(), &[good], NOW).len(), 1);
}

#[test]
fn a_file_that_is_not_ours_is_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let limit = weekly(Agent::Claude, 100, NOW, NOW + DAY);
    let kept = |resets: i64, points: &str| {
        format!(r#"[{{"agent":"claude","resets_at":{resets},"points":{points}}}]"#)
    };
    let ends = NOW + DAY;
    let bad = [
        "nonsense".to_owned(),
        " ".repeat(70_000),
        kept(i64::MIN, "[]"),
        kept(i64::MAX, "[[1,1]]"),
        kept(ends, "[[5,1]]"),
        kept(ends, &format!("[[{},1],[{},2]]", NOW - 5, NOW - 9)),
        kept(ends, &format!("[[{},99999]]", NOW - 5)),
    ];
    for text in bad {
        fs::write(&path, &text).unwrap();
        let paces = record(dir.path(), std::slice::from_ref(&limit), NOW);
        let text: String = text.chars().take(80).collect();
        assert_eq!(paces[0].points, [(NOW, 100)], "{text}");
    }
}

#[test]
fn readings_of_a_clock_that_was_ahead_do_not_stay() {
    let dir = tempfile::tempdir().unwrap();
    let ends = NOW + 5 * DAY;
    let ahead = NOW + 2 * DAY;
    let _ = record(dir.path(), &[weekly(Agent::Claude, 300, NOW, ends)], NOW);
    let _ = record(
        dir.path(),
        &[weekly(Agent::Claude, 310, ahead, ends)],
        ahead,
    );
    let at = NOW + 3600;
    let paces = record(dir.path(), &[weekly(Agent::Claude, 320, at, ends)], at);
    assert_eq!(paces[0].points, [(NOW, 300), (at, 320)]);
}

/// Another program has it open: a copy, an antivirus.
#[test]
fn a_file_that_cannot_be_read_now_is_not_written_over() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_DELETE: u32 = 4;
    let dir = tempfile::tempdir().unwrap();
    let ends = NOW + 5 * DAY;
    for n in 0..3 {
        let at = NOW + n * 3600;
        let _ = record(dir.path(), &[weekly(Agent::Claude, 100, at, ends)], at);
    }
    let path = dir.path().join(FILE);
    let before = fs::read(&path).unwrap();
    let mut held = fs::OpenOptions::new();
    let held = held.read(true).share_mode(FILE_SHARE_DELETE).open(&path);
    let held = held.unwrap();
    let at = NOW + 9 * 3600;
    let limit = weekly(Agent::Claude, 200, at, ends);
    let paces = record(dir.path(), std::slice::from_ref(&limit), at);
    assert_eq!(paces[0].points, [(at, 200)]);
    drop(held);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(record(dir.path(), &[limit], at)[0].points.len(), 4);
}
