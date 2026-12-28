//! Whole scans over made-up homes: never the user's.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use dolf_usage::{Agent, LocalClock, Roots, Usage, scan};

const NOW: i64 = 1_798_480_436_045; // 2026-12-28T17:53:56.045Z

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn cache(&self) -> PathBuf {
        self.dir.path().join("data").join("usage.json")
    }

    fn write(&self, file: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn scan(&self) -> Usage {
        let mut clock = LocalClock::with_offset(NOW, |_| Some(0));
        let roots = Roots::new(self.dir.path(), None, None);
        let stop = AtomicBool::new(false);
        scan(&roots, Some(&self.cache()), &mut clock, &stop).unwrap()
    }
}

fn asked(at: &str) -> String {
    format!(
        r#"{{"type":"user","message":{{"role":"user","content":"secret prompt"}},"timestamp":"2026-12-28T{at}Z"}}"#
    )
}

fn answered(at: &str, id: &str, output: u64) -> String {
    format!(
        r#"{{"message":{{"model":"claude-opus-5-6","id":"{id}","role":"assistant","content":[],"usage":{{"input_tokens":10,"output_tokens":{output}}}}},"requestId":"r","type":"assistant","timestamp":"2026-12-28T{at}Z"}}"#
    )
}

fn total(u: &Usage) -> (u32, u32, u64) {
    u.rows.iter().fold((0, 0, 0), |t, r| {
        (t.0 + r.turns, t.1 + r.tasks, t.2 + r.output)
    })
}

const ONE: &str = r".claude\projects\secret-project\one.jsonl";
const TWO: &str = r".claude\projects\secret-project\two.jsonl";

#[test]
fn only_what_changed_is_read_again() {
    let home = Home::new();
    let first = [asked("10:00:00"), answered("10:00:05", "a", 7)].join("\n");
    home.write(ONE, &first);
    home.write(TWO, &answered("11:00:00", "b", 1));
    let u = home.scan();
    assert_eq!((u.stats.logs, u.stats.read, u.stats.failed), (2, 2, 0));
    assert_eq!(total(&u), (2, 1, 8));

    let again = home.scan();
    assert_eq!((again.stats.logs, again.stats.read), (2, 0));
    assert_eq!(again.rows, u.rows);

    home.write(ONE, &[first, answered("10:00:09", "c", 100)].join("\n"));
    let grown = home.scan();
    assert_eq!(grown.stats.read, 1);
    assert_eq!(total(&grown), (3, 1, 108));
}

#[test]
fn a_deleted_log_is_remembered() {
    let home = Home::new();
    let path = home.write(ONE, &answered("10:00:05", "a", 7));
    let before = home.scan();
    fs::remove_file(path).unwrap();
    let after = home.scan();
    assert_eq!(after.stats.logs, 0);
    assert_eq!(after.rows, before.rows);
    // Even when another log makes the cache be written again.
    home.write(TWO, &answered("11:00:00", "b", 1));
    home.scan();
    assert_eq!(total(&home.scan()), (2, 0, 8));
}

#[test]
fn a_copied_conversation_counts_once() {
    let home = Home::new();
    let one = [asked("10:00:00"), answered("10:00:05", "a", 7)].join("\n");
    home.write(ONE, &one);
    assert_eq!(total(&home.scan()), (1, 1, 7));
    // A fork: the same lines, then its own.
    let fork = [
        one.clone(),
        asked("10:01:00"),
        answered("10:01:01", "b", 30),
    ]
    .join("\n");
    home.write(TWO, &fork);
    assert_eq!(total(&home.scan()), (2, 2, 37));
    // Whichever is read again, nothing is counted twice or lost.
    home.write(TWO, &[fork, answered("10:02:00", "c", 100)].join("\n"));
    assert_eq!(total(&home.scan()), (3, 2, 137));
    home.write(ONE, &[one, answered("10:03:00", "d", 1000)].join("\n"));
    assert_eq!(total(&home.scan()), (4, 2, 1137));
    fs::remove_file(home.cache()).unwrap();
    assert_eq!(total(&home.scan()), (4, 2, 1137));
}

#[test]
fn both_agents_are_added_up_apart() {
    let home = Home::new();
    home.write(ONE, &answered("10:00:05", "a", 7));
    let record = r#"{"timestamp":"2026-12-28T10:30:00Z","type":"token_usage_record","payload":{"response_id":"x","model":"gpt-6.3-astra","usage":{"input_tokens":9,"output_tokens":2}}}"#;
    let limit = r#"{"timestamp":"2026-12-28T10:30:01Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"limit_id":"codex","primary":{"used_percent":12.5,"window_minutes":300,"resets_at":1798490000}}}}"#;
    home.write(
        r".codex\sessions\2026\12\28\rollout-x.jsonl",
        &[record, limit].join("\n"),
    );
    for u in [home.scan(), home.scan()] {
        let agents: Vec<(Agent, &str, u8)> = u
            .rows
            .iter()
            .map(|r| (r.agent, r.model.as_str(), r.hour))
            .collect();
        assert_eq!(
            agents,
            [
                (Agent::Claude, "claude-opus-5-6", 10),
                (Agent::Codex, "gpt-6.3-astra", 10)
            ]
        );
        assert_eq!(u.limits.len(), 1);
        assert_eq!(u.limits[0].used_permille, 125);
    }
}

#[test]
fn the_cache_holds_nothing_private() {
    let home = Home::new();
    home.write(
        ONE,
        &[asked("10:00:00"), answered("10:00:05", "msg_id", 7)].join("\n"),
    );
    home.scan();
    let text = fs::read_to_string(home.cache()).unwrap();
    for private in ["secret", "prompt", "project", "msg_id", "jsonl", "one"] {
        assert!(!text.contains(private), "{private}");
    }
}

#[test]
fn a_stop_writes_nothing() {
    let home = Home::new();
    home.write(ONE, &answered("10:00:05", "a", 7));
    let mut clock = LocalClock::with_offset(NOW, |_| Some(0));
    let roots = Roots::new(home.dir.path(), None, None);
    let stop = AtomicBool::new(true);
    assert!(scan(&roots, Some(&home.cache()), &mut clock, &stop).is_none());
    assert!(!home.cache().exists());
}

#[test]
fn an_unreadable_log_keeps_what_was_known() {
    use std::os::windows::fs::OpenOptionsExt;
    let home = Home::new();
    let path = home.write(ONE, &answered("10:00:05", "a", 7));
    home.scan();
    home.write(ONE, &answered("10:00:05", "a", 70_000));
    // Nobody else can open it.
    let _locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .unwrap();
    let u = home.scan();
    assert_eq!((u.stats.failed, total(&u)), (1, (1, 0, 7)));
}

#[test]
fn a_home_without_agents_is_empty_and_leaves_no_file() {
    let home = Home::new();
    let u = home.scan();
    assert_eq!(u, Usage::default());
    assert!(!Path::new(&home.cache()).exists());
}
