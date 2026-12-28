use super::*;
use std::fs;

#[test]
fn roots_follow_the_agents_variables() {
    let home = Path::new(r"C:\Users\me");
    let plain = Roots::new(home, None, None);
    assert_eq!(plain.claude, Some(home.join(".claude")));
    assert_eq!(plain.claude_moved, None);
    assert_eq!(plain.codex, Some(home.join(".codex")));
    let moved = Roots::new(
        home,
        Some(OsStr::new(r"D:\cc")),
        Some(OsStr::new(r"D:\codex")),
    );
    assert_eq!(moved.claude, plain.claude);
    assert_eq!(moved.claude_moved, Some(PathBuf::from(r"D:\cc")));
    assert_eq!(moved.codex, Some(PathBuf::from(r"D:\codex")));
    for bad in [
        r"\\server\share",
        r"\\?\UNC\s\x",
        "relative",
        r"C:rel",
        r"\x",
        "",
    ] {
        let v = Some(OsStr::new(bad));
        assert_eq!(Roots::new(home, v, v), plain, "{bad}");
    }
    let same = Roots::new(home, Some(OsStr::new(r"c:\users\me\.claude")), None);
    assert_eq!(same, plain);
    assert_eq!(
        Roots::new(Path::new(r"\\s\h"), None, None),
        Roots::default()
    );
}

fn write(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "{}").unwrap();
}

fn find(home: &Path) -> Vec<Log> {
    logs(&Roots::new(home, None, None), &AtomicBool::new(false)).0
}

/// Runs a command of `cmd`, which has some that nothing else has.
fn cmd(args: &[&OsStr]) {
    let done = std::process::Command::new("cmd")
        .args(["/d", "/c"])
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}

fn junction(link: &Path, to: &Path) {
    cmd(&["mklink".as_ref(), "/J".as_ref(), link.as_ref(), to.as_ref()]);
}

#[test]
fn only_the_logs_are_found() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    for f in [
        r".claude\projects\p\one.jsonl",
        r".claude\projects\p\one\subagents\agent-1.jsonl",
        r".claude\projects\q\two\subagents\agent-1.jsonl",
        r".claude\projects\p\memory\note.md",
        r".claude\.credentials.json",
        r".claude\history.jsonl",
        r".codex\sessions\2026\12\28\rollout-a.jsonl",
        r".codex\sessions\2026\12\28\other.jsonl",
        r".codex\archived_sessions\rollout-b.jsonl",
        r".codex\auth.json",
    ] {
        write(&home.join(f));
    }
    let found = find(home);
    let of = |a| found.iter().filter(|l| l.agent == a).count();
    assert_eq!((of(Agent::Claude), of(Agent::Codex)), (3, 2));
    assert_eq!(found.iter().filter(|l| l.subagent).count(), 2);
    let keys: std::collections::HashSet<u64> = found.iter().map(|l| l.key).collect();
    assert_eq!(keys.len(), 5);
}

#[test]
fn an_archived_session_keeps_its_key() {
    let dir = tempfile::tempdir().unwrap();
    let live = dir
        .path()
        .join(r".codex\sessions\2026\12\28\rollout-a.jsonl");
    write(&live);
    let before = find(dir.path());
    let archived = dir.path().join(r".codex\archived_sessions\rollout-a.jsonl");
    fs::create_dir_all(archived.parent().unwrap()).unwrap();
    fs::rename(&live, &archived).unwrap();
    assert_eq!(find(dir.path())[0].key, before[0].key);
}

#[test]
fn junctions_are_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    write(&home.join(r".claude\projects\p\one.jsonl"));
    let outside = dir.path().join("outside");
    write(&outside.join("two.jsonl"));
    let link = home.join(r".claude\projects\linked");
    junction(&link, &outside);
    assert!(link.join("two.jsonl").exists());
    assert_eq!(find(&home).len(), 1);
}

#[test]
fn missing_folders_and_a_stop_find_nothing() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(find(dir.path()).len(), 0);
    write(&dir.path().join(r".claude\projects\p\one.jsonl"));
    let roots = Roots::new(dir.path(), None, None);
    assert_eq!(logs(&roots, &AtomicBool::new(true)).0.len(), 0);
}

#[test]
fn the_folder_of_an_agent_can_be_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let (home, dotfiles) = (dir.path().join("home"), dir.path().join("dotfiles"));
    write(&dotfiles.join(r"projects\p\one.jsonl"));
    fs::create_dir(&home).unwrap();
    // A link to a link.
    junction(&home.join("via"), &dotfiles);
    junction(&home.join(".claude"), &home.join("via"));
    assert_eq!(resolve(&home.join(".claude")), Some(dotfiles.clone()));
    assert_eq!(find(&home).len(), 1);
    // One that leads to itself ends.
    fs::remove_dir(home.join("via")).unwrap();
    junction(&home.join("via"), &home.join(".claude"));
    assert_eq!(resolve(&home.join(".claude")), None);
    assert_eq!(find(&home).len(), 0);
}

#[test]
fn what_is_only_in_the_cloud_is_not_opened() {
    let dir = tempfile::tempdir().unwrap();
    for f in [r"p\here.jsonl", r"p\away.jsonl", r"q\inside.jsonl"] {
        write(&dir.path().join(r".claude\projects").join(f));
    }
    assert_eq!(find(dir.path()).len(), 3);
    for away in [r"p\away.jsonl", "q"] {
        let path = dir.path().join(r".claude\projects").join(away);
        cmd(&[
            "attrib".as_ref(),
            "+O".as_ref(),
            path.as_ref(),
            "/D".as_ref(),
        ]);
    }
    let found = find(dir.path());
    assert_eq!(found.len(), 1);
    assert!(found[0].path.ends_with("here.jsonl"));
}

#[test]
fn a_log_too_long_is_left_out_and_told() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(r".claude\projects\p\one.jsonl");
    write(&path);
    cmd(&[
        "fsutil".as_ref(),
        "sparse".as_ref(),
        "setflag".as_ref(),
        path.as_ref(),
    ]);
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    let roots = Roots::new(dir.path(), None, None);
    for (size, count) in [(MAX_LOG_BYTES, 1), (MAX_LOG_BYTES + 1, 0)] {
        file.set_len(size).unwrap();
        file.sync_all().unwrap();
        // The folder tells the size once the file is closed.
        drop(fs::File::open(&path).unwrap());
        let (found, partial) = logs(&roots, &AtomicBool::new(false));
        assert_eq!((found.len(), partial), (count, count == 0), "{size}");
    }
}

#[test]
fn the_newest_logs_are_the_ones_kept() {
    let log = |key, modified| Log {
        path: PathBuf::from(format!("{key}-{modified}")),
        agent: Agent::Claude,
        key,
        subagent: false,
        size: 1,
        modified,
    };
    let all = || vec![log(1, 10), log(2, 40), log(3, 20), log(1, 30)];
    let kept = |max| {
        let (logs, more) = newest(all(), max);
        let kept: Vec<_> = logs.iter().map(|l| (l.key, l.modified)).collect();
        (kept, more)
    };
    assert_eq!(kept(3), (vec![(2, 40), (1, 30), (3, 20)], false));
    assert_eq!(kept(2), (vec![(2, 40), (1, 30)], true));
}

#[test]
fn a_link_never_leads_to_the_network() {
    let link = Path::new(r"C:\Users\me\.claude");
    let to = |to: &str| target(link, Path::new(to));
    assert_eq!(to(r"D:\dot"), Some(PathBuf::from(r"D:\dot")));
    assert_eq!(to("dot"), Some(PathBuf::from(r"C:\Users\me\dot")));
    for away in [
        r"\\server\share",
        r"\\?\UNC\server\share",
        r"\\.\pipe\x",
        r"\\?\Volume{0}\x",
    ] {
        assert_eq!(to(away), None, "{away}");
    }
}
