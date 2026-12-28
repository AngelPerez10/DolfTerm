//! Finds the logs without following links.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use crate::{Agent, stable_hash};

/// Folders below the one that holds the logs.
const MAX_DEPTH: u32 = 6;
/// Logs of one agent that are looked at.
const MAX_FILES: usize = 20_000;

/// Where the agents keep their files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roots {
    claude: Vec<PathBuf>,
    codex: Vec<PathBuf>,
}

impl Roots {
    /// The folders of a user with profile folder `home`. `claude_config` and `codex_home` are
    /// the values of `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, which move them; one that is not an
    /// absolute path with a drive letter is ignored (a UNC path would reach the network).
    #[must_use]
    pub fn new(home: &Path, claude_config: Option<&OsStr>, codex_home: Option<&OsStr>) -> Self {
        let moved = |v: Option<&OsStr>| v.map(PathBuf::from).filter(|p| is_local(p));
        let own = |name: &str| Some(home.join(name)).filter(|p| is_local(p));
        let mut claude: Vec<PathBuf> = moved(claude_config).into_iter().collect();
        claude.extend(own(".claude").filter(|p| !claude.contains(p)));
        Self {
            claude,
            codex: moved(codex_home)
                .or_else(|| own(".codex"))
                .into_iter()
                .collect(),
        }
    }
}

fn is_local(p: &Path) -> bool {
    p.is_absolute()
        && matches!(
            p.components().next(),
            Some(Component::Prefix(x))
                if matches!(x.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        )
}

/// A log on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Log {
    pub(crate) path: PathBuf,
    pub(crate) agent: Agent,
    /// Names it in the cache, which must not hold paths.
    pub(crate) key: u64,
    /// The log of a Claude Code subagent.
    pub(crate) subagent: bool,
    pub(crate) size: u64,
    /// Last write, in Unix milliseconds.
    pub(crate) modified: i64,
}

/// Every log under the roots, oldest first.
pub(crate) fn logs(roots: &Roots, stop: &AtomicBool) -> Vec<Log> {
    let mut found = Vec::new();
    for root in &roots.claude {
        let base = root.join("projects");
        let mut files = Vec::new();
        walk(&base, MAX_DEPTH, stop, &mut files);
        found.extend(files.into_iter().filter_map(|path| {
            path.extension().filter(|e| *e == "jsonl")?;
            // Two projects can share a file name (subagents are numbered), not a relative path.
            let relative = path
                .strip_prefix(&base)
                .ok()?
                .to_string_lossy()
                .into_owned();
            let subagent = path
                .parent()?
                .components()
                .any(|c| c.as_os_str() == "subagents");
            log(path, Agent::Claude, &relative, subagent)
        }));
    }
    for root in &roots.codex {
        for folder in ["sessions", "archived_sessions"] {
            let mut files = Vec::new();
            walk(&root.join(folder), MAX_DEPTH, stop, &mut files);
            found.extend(files.into_iter().filter_map(|path| {
                // The name alone: archiving a session moves its file.
                let name = path.file_name()?.to_str()?.to_owned();
                name.strip_prefix("rollout-")?.strip_suffix(".jsonl")?;
                log(path, Agent::Codex, &name, false)
            }));
        }
    }
    found.sort_by_key(|l| (l.modified, l.key));
    found
}

fn log(path: PathBuf, agent: Agent, name: &str, subagent: bool) -> Option<Log> {
    // Asks the file itself: what the folder says of a file someone is writing can be old.
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let agent_name = match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
    };
    Some(Log {
        key: stable_hash(&[agent_name, name]),
        path,
        agent,
        subagent,
        size: meta.len(),
        modified: i64::try_from(modified.as_millis()).ok()?,
    })
}

/// Adds the files under `dir` to `out`. Links (symbolic links and junctions), `dir` included,
/// are left out, so the walk stays where it started and always ends.
fn walk(dir: &Path, depth: u32, stop: &AtomicBool, out: &mut Vec<PathBuf>) {
    if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if stop.load(Ordering::Relaxed) || out.len() >= MAX_FILES {
            return;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() && depth > 0 {
            walk(&entry.path(), depth - 1, stop, out);
        } else if kind.is_file() {
            out.push(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn roots_follow_the_agents_variables() {
        let home = Path::new(r"C:\Users\me");
        let plain = Roots::new(home, None, None);
        assert_eq!(plain.claude, [home.join(".claude")]);
        assert_eq!(plain.codex, [home.join(".codex")]);
        let moved = Roots::new(
            home,
            Some(OsStr::new(r"D:\cc")),
            Some(OsStr::new(r"D:\codex")),
        );
        assert_eq!(
            moved.claude,
            [PathBuf::from(r"D:\cc"), home.join(".claude")]
        );
        assert_eq!(moved.codex, [PathBuf::from(r"D:\codex")]);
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
        let same = Roots::new(home, Some(OsStr::new(r"C:\Users\me\.claude")), None);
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
        logs(&Roots::new(home, None, None), &AtomicBool::new(false))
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
        let made = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .output()
            .unwrap();
        assert!(made.status.success());
        assert!(link.join("two.jsonl").exists());
        assert_eq!(find(&home).len(), 1);
    }

    #[test]
    fn missing_folders_and_a_stop_find_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(find(dir.path()).len(), 0);
        write(&dir.path().join(r".claude\projects\p\one.jsonl"));
        let roots = Roots::new(dir.path(), None, None);
        assert_eq!(logs(&roots, &AtomicBool::new(true)).len(), 0);
    }
}
