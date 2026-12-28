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
        self.scan_in(&Roots::new(self.dir.path(), None, None))
    }

    fn scan_in(&self, roots: &Roots) -> Usage {
        let mut clock = LocalClock::with_offset(NOW, |_| Some(0));
        let stop = AtomicBool::new(false);
        scan(roots, Some(&self.cache()), &mut clock, &stop).unwrap()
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

fn recorded(id: &str, output: u64) -> String {
    format!(
        r#"{{"timestamp":"2026-12-28T10:30:00Z","type":"token_usage_record","payload":{{"response_id":"{id}","model":"gpt-6.3-astra","usage":{{"input_tokens":9,"output_tokens":{output}}}}}}}"#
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
    let record = recorded("x", 2);
    let limit = r#"{"timestamp":"2026-12-28T10:30:01Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"limit_id":"codex","primary":{"used_percent":12.5,"window_minutes":300,"resets_at":1798490000}}}}"#;
    home.write(
        r".codex\sessions\2026\12\28\rollout-x.jsonl",
        &[&record, limit].join("\n"),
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

/// Codex writes on without closing its file, and the folder tells the old size until it does.
#[test]
fn a_rollout_still_open_is_read_to_its_end() {
    use std::io::Write as _;
    let home = Home::new();
    let path = home.write(
        r".codex\sessions\2026\12\28\rollout-x.jsonl",
        &(recorded("x", 2) + "\n"),
    );
    assert_eq!(total(&home.scan()), (1, 0, 2));
    let mut open = fs::OpenOptions::new().append(true).open(path).unwrap();
    for (id, output) in [("y", 5), ("z", 40)] {
        writeln!(open, "{}", recorded(id, output)).unwrap();
    }
    assert_eq!(total(&home.scan()), (3, 0, 47));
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

/// `CLAUDE_CONFIG_DIR` on a copy of the folder, where the conversation went on.
#[test]
fn a_copied_config_folder_counts_once_and_always_the_same() {
    let home = Home::new();
    let first = answered("10:00:05", "a", 7);
    home.write(ONE, &first);
    let moved = home.dir.path().join("moved");
    let roots = Roots::new(home.dir.path(), Some(moved.as_os_str()), None);
    assert_eq!(total(&home.scan_in(&roots)), (1, 0, 7));
    let went_on = [first, answered("11:00:00", "b", 30)].join("\n");
    let copy = ONE.replacen(".claude", "moved", 1);
    home.write(&copy, &went_on);
    for _ in 0..3 {
        assert_eq!(total(&home.scan_in(&roots)), (2, 0, 37));
    }
    // Nor is anything lost if both go on.
    home.write(&copy, &[went_on, answered("11:05:00", "c", 100)].join("\n"));
    home.write(
        ONE,
        &[
            answered("10:00:05", "a", 7),
            answered("12:00:00", "d", 1000),
        ]
        .join("\n"),
    );
    for _ in 0..2 {
        assert_eq!(total(&home.scan_in(&roots)), (4, 0, 1137));
    }
}

thread_local! {
    /// A file held until the scan starts reading logs, which is after it read the cache.
    static HELD: std::cell::RefCell<Option<fs::File>> = const { std::cell::RefCell::new(None) };
}

/// An antivirus or a backup can hold the file for a moment: what only it remembers must survive.
#[test]
fn a_cache_that_cannot_be_read_now_is_not_written_over() {
    use std::os::windows::fs::OpenOptionsExt;
    let home = Home::new();
    let gone = home.write(ONE, &answered("10:00:05", "a", 7));
    home.scan();
    fs::remove_file(gone).unwrap();
    home.write(TWO, &answered("11:00:00", "b", 30));
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(home.cache())
        .unwrap();
    HELD.set(Some(held));
    let mut clock = LocalClock::with_offset(NOW, |_| {
        HELD.take();
        Some(0)
    });
    let roots = Roots::new(home.dir.path(), None, None);
    let stop = AtomicBool::new(false);
    let u = scan(&roots, Some(&home.cache()), &mut clock, &stop).unwrap();
    assert_eq!(total(&u), (1, 0, 30), "only what is on disk");
    assert_eq!(total(&home.scan()), (2, 0, 37));
}

#[test]
fn the_cache_of_a_newer_version_is_left_alone() {
    let home = Home::new();
    let newer = r#"{"format":2,"logs":"another shape"}"#;
    home.write(r"data\usage.json", newer);
    home.write(ONE, &answered("10:00:05", "a", 7));
    assert_eq!(total(&home.scan()), (1, 0, 7));
    assert_eq!(fs::read_to_string(home.cache()).unwrap(), newer);
}

#[test]
fn a_damaged_cache_is_set_aside() {
    let home = Home::new();
    home.write(r"data\usage.json", r#"{"format":1,"logs":[{"ag"#);
    home.write(ONE, &answered("10:00:05", "a", 7));
    home.scan();
    assert_eq!(home.scan().stats.read, 0, "the new one is good");
    let aside = home.cache().with_extension("json.damaged");
    assert!(fs::read_to_string(aside).unwrap().ends_with(r#""ag"#));
}

#[test]
fn a_damaged_cache_cannot_break_the_numbers() {
    let home = Home::new();
    let limit = format!(r#"["",300,{},1799000000,1]"#, u32::MAX);
    let many = vec![limit; 1000].join(",");
    home.write(
        r"data\usage.json",
        &format!(r#"{{"format":1,"logs":[{{"agent":"codex","key":"1","size":1,"modified":1,"reading":1,"models":[],"hours":[],"limits":[{many}]}}]}}"#),
    );
    let u = home.scan();
    assert_eq!(u.limits.len(), 1);
    assert_eq!(u.limits[0].used_permille, 10_000);
}
