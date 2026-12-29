//! Finds the logs without leaving the folders of the agents.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use crate::{Agent, stable_hash};

/// Folders below the one that holds the logs.
const MAX_DEPTH: u32 = 6;
/// Files and folders looked at below one folder.
const MAX_ENTRIES: usize = 500_000;
/// Logs read of one agent: the newest.
const MAX_LOGS: usize = 20_000;
/// Longest log that is read.
const MAX_LOG_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Links followed from the folder of an agent.
const MAX_LINKS: u32 = 8;

/// Where the agents keep their files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roots {
    claude: Option<PathBuf>,
    /// Where `CLAUDE_CONFIG_DIR` says, besides `claude`: what was there before stays there.
    claude_moved: Option<PathBuf>,
    codex: Option<PathBuf>,
}

impl Roots {
    /// The folders of the user with profile folder `home`, where this process's environment says.
    #[must_use]
    pub fn from_env(home: &Path) -> Self {
        let var = std::env::var_os;
        Self::new(
            home,
            var("CLAUDE_CONFIG_DIR").as_deref(),
            var("CODEX_HOME").as_deref(),
        )
    }

    /// The folders of a user with profile folder `home`. `claude_config` and `codex_home` are
    /// the values of `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, which move them; one that is not an
    /// absolute path with a drive letter is ignored (a UNC path would reach the network).
    #[must_use]
    pub fn new(home: &Path, claude_config: Option<&OsStr>, codex_home: Option<&OsStr>) -> Self {
        let moved = |v: Option<&OsStr>| v.map(PathBuf::from).filter(|p| is_local(p));
        let own = |name: &str| Some(home.join(name)).filter(|p| is_local(p));
        let claude = own(".claude");
        let same = |p: &PathBuf| {
            claude
                .as_ref()
                .is_some_and(|c| c.as_os_str().eq_ignore_ascii_case(p))
        };
        Self {
            claude_moved: moved(claude_config).filter(|p| !same(p)),
            claude,
            codex: moved(codex_home).or_else(|| own(".codex")),
        }
    }
}

pub(crate) fn is_local(p: &Path) -> bool {
    p.is_absolute()
        && matches!(
            p.components().next(),
            Some(Component::Prefix(x))
                if matches!(x.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        )
}

/// `root`, or where it leads if it is itself a link, as some keep their settings; `None` if that
/// is not a drive of this computer. The links are read, never opened.
fn resolve(root: &Path) -> Option<PathBuf> {
    let mut at = root.to_path_buf();
    for _ in 0..MAX_LINKS {
        if !std::fs::symlink_metadata(&at).ok()?.is_symlink() {
            return Some(at);
        }
        at = target(&at, &std::fs::read_link(&at).ok()?)?;
    }
    None
}

/// Where a link at `link` that says `to` leads, if it is a drive of this computer.
fn target(link: &Path, to: &Path) -> Option<PathBuf> {
    Some(link.parent()?.join(to)).filter(|p| is_local(p))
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

/// The logs under the roots, oldest first, and whether some were left out: too many or too long.
pub(crate) fn logs(roots: &Roots, stop: &AtomicBool) -> (Vec<Log>, bool) {
    let mut walk = Walk {
        stop,
        partial: false,
    };
    let mut claude = Vec::new();
    // Each folder has its own keys: a conversation copied from one to the other can go on in
    // both, and the ids of its responses tell what is a copy.
    for (root, place) in [(&roots.claude, false), (&roots.claude_moved, true)] {
        if let Some(root) = root {
            claude.extend(claude_logs(&mut walk, root, place));
        }
    }
    let codex = roots.codex.iter().flat_map(|r| codex_logs(&mut walk, r));
    let codex = codex.collect();
    let mut found = Vec::new();
    for logs in [claude, codex] {
        let (logs, partial) = newest(logs, MAX_LOGS);
        walk.partial |= partial;
        found.extend(logs);
    }
    found.sort_by_key(|l| (l.modified, l.key));
    (found, walk.partial)
}

fn claude_logs(walk: &mut Walk<'_>, root: &Path, moved: bool) -> Vec<Log> {
    let Some(base) = resolve(root).map(|r| r.join("projects")) else {
        return Vec::new();
    };
    let place = root.to_string_lossy();
    let mut logs = Vec::new();
    for (path, meta) in walk.files(&base) {
        // Two projects can share a file name (subagents are numbered), not a relative path.
        let relative = path.strip_prefix(&base).unwrap_or(&path).to_string_lossy();
        let slug = Agent::Claude.slug();
        let key = if moved {
            stable_hash(&[slug, &place, &relative])
        } else {
            stable_hash(&[slug, &relative])
        };
        let folder = path.parent().unwrap_or(&base);
        let subagent = folder.components().any(|c| c.as_os_str() == "subagents");
        logs.extend(walk.log(path, &meta, Agent::Claude, key, subagent));
    }
    logs
}

fn codex_logs(walk: &mut Walk<'_>, root: &Path) -> Vec<Log> {
    let Some(root) = resolve(root) else {
        return Vec::new();
    };
    let mut logs = Vec::new();
    for folder in ["sessions", "archived_sessions"] {
        for (path, _) in walk.files(&root.join(folder)) {
            // The name alone: archiving a session moves its file.
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if !name.starts_with("rollout-") {
                continue;
            }
            let key = stable_hash(&[Agent::Codex.slug(), &name]);
            // Codex keeps its file open, and until it closes it the folder tells an old size.
            if let Ok(meta) = std::fs::symlink_metadata(&path) {
                logs.extend(walk.log(path, &meta, Agent::Codex, key, false));
            }
        }
    }
    logs
}

/// The newest `max` of `logs`, and whether there were more. Of two with the same key only the
/// newest is the log; the other is a copy left behind.
fn newest(mut logs: Vec<Log>, max: usize) -> (Vec<Log>, bool) {
    logs.sort_by_key(|l| std::cmp::Reverse(l.modified));
    let mut keys = HashSet::new();
    logs.retain(|l| keys.insert(l.key));
    let more = logs.len() > max;
    logs.truncate(max);
    (logs, more)
}

struct Walk<'a> {
    stop: &'a AtomicBool,
    /// Whether something was left out.
    partial: bool,
}

impl Walk<'_> {
    /// The `.jsonl` files under `dir`, with what the folder says of them: asking each file takes most of the time of a scan that has nothing to read. Links (symbolic links and
    /// junctions), `dir` included, are left out, so the walk stays where it started and always
    /// ends; and so is what is only in the cloud, which looking inside would download.
    fn files(&mut self, dir: &Path) -> Vec<(PathBuf, Metadata)> {
        let mut found = Vec::new();
        let mut left = MAX_ENTRIES;
        let mut folders = Vec::new();
        if std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && is_here(&m)) {
            folders.push((dir.to_path_buf(), 0));
        }
        while let Some((folder, depth)) = folders.pop() {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.flatten() {
                if self.stop.load(Ordering::Relaxed) {
                    return Vec::new();
                }
                if left == 0 {
                    self.partial = true;
                    return found;
                }
                left -= 1;
                // Of the entry itself, never of what a link points to.
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if !is_here(&meta) {
                    continue;
                }
                if meta.is_dir() && depth < MAX_DEPTH {
                    folders.push((entry.path(), depth + 1));
                } else if meta.is_file() && is_jsonl(&entry.file_name()) {
                    found.push((entry.path(), meta));
                }
            }
        }
        found
    }

    fn log(
        &mut self,
        path: PathBuf,
        meta: &Metadata,
        agent: Agent,
        key: u64,
        subagent: bool,
    ) -> Option<Log> {
        if !meta.is_file() {
            return None;
        }
        if meta.len() > MAX_LOG_BYTES {
            self.partial = true;
            return None;
        }
        let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Log {
            path,
            agent,
            key,
            subagent,
            size: meta.len(),
            modified: i64::try_from(modified.as_millis()).ok()?,
        })
    }
}

fn is_jsonl(name: &OsStr) -> bool {
    Path::new(name).extension().is_some_and(|e| e == "jsonl")
}

/// Whether the content is on this computer, and not only in the cloud (`OneDrive` and others).
pub(crate) fn is_here(meta: &Metadata) -> bool {
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    meta.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) == 0
}

#[cfg(test)]
mod tests;
