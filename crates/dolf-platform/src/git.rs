//! Bounded, process-free reader of the current git branch (security rule S23).

use crate::fsutil::read_bounded;
use std::path::{Component, Path, PathBuf, Prefix};

/// Maximum bytes read from `HEAD` or from a `.git` indirection file.
pub const GIT_HEAD_MAX_BYTES: u64 = 4096;
/// Maximum characters kept from a branch name.
pub const BRANCH_MAX_CHARS: usize = 128;

/// Invisible and bidirectional formatting characters stripped from branch names (kept in sync
/// with `dolf-term`'s sanitiser, duplicated here to avoid a dependency).
const fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Resolves the git directory of `folder`: `.git` itself when it is a folder, or the target of its
/// `gitdir:` line when it is a file (exactly one indirection, absolute result required).
fn git_dir(folder: &Path) -> Option<PathBuf> {
    let dot_git = folder.join(".git");
    let meta = std::fs::metadata(&dot_git).ok()?;
    if meta.is_dir() {
        return Some(dot_git);
    }
    if !meta.is_file() {
        return None;
    }
    let text = read_bounded(&dot_git, GIT_HEAD_MAX_BYTES).ok()??;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    if target.is_empty() {
        return None;
    }
    // A relative target with `..` reaching another local HEAD is deliberate (worktrees and
    // submodules); it only discloses a sanitised branch name.
    let target = Path::new(target);
    let resolved = if target.is_absolute() {
        target.to_path_buf()
    } else {
        folder.join(target)
    };
    // Only local drive-letter targets: UNC shares (NTLM leak) and device paths such as
    // `\\.\pipe\x` or `\\?\GLOBALROOT\..` are never opened.
    let is_drive = matches!(
        resolved.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    );
    (resolved.is_absolute() && is_drive).then_some(resolved)
}

fn sanitise(raw: &str) -> Option<String> {
    let name: String = raw
        .chars()
        .filter(|c| !c.is_control() && !is_invisible_format(*c))
        .take(BRANCH_MAX_CHARS)
        .collect();
    let name = name.trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// The current branch of the repository in `folder`, or the first 7 characters of the commit for a
/// detached `HEAD`. Returns `None` for anything else, including any read failure.
#[must_use]
pub fn branch_of(folder: &Path) -> Option<String> {
    let head = read_bounded(&git_dir(folder)?.join("HEAD"), GIT_HEAD_MAX_BYTES).ok()??;
    let line = head.lines().next()?.trim();
    if let Some(branch) = line.strip_prefix("ref: refs/heads/") {
        return sanitise(branch);
    }
    let is_hash = matches!(line.len(), 40 | 64) && line.bytes().all(|b| b.is_ascii_hexdigit());
    is_hash.then(|| line[..7].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_with_head(head: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".git")).unwrap();
        std::fs::write(dir.path().join(".git").join("HEAD"), head).unwrap();
        dir
    }

    #[test]
    fn branch_from_head_ref() {
        let d = repo_with_head("ref: refs/heads/feat/x\n");
        assert_eq!(branch_of(d.path()).as_deref(), Some("feat/x"));
    }

    #[test]
    fn detached_head_shows_short_hash() {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let d = repo_with_head(&format!("{hash}\n"));
        assert_eq!(branch_of(d.path()).as_deref(), Some("0123456"));
    }

    #[test]
    fn branch_follows_one_gitdir_indirection_only() {
        let root = tempfile::tempdir().unwrap();
        let target_dir = root.path().join("target_dir");
        std::fs::create_dir(&target_dir).unwrap();
        std::fs::write(target_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let wt = root.path().join("wt");
        std::fs::create_dir(&wt).unwrap();
        std::fs::write(
            wt.join(".git"),
            format!("gitdir: {}\n", target_dir.display()),
        )
        .unwrap();
        assert_eq!(branch_of(&wt).as_deref(), Some("main"));

        // Relative target resolves against the folder holding the `.git` file.
        let rel_wt = root.path().join("rel_wt");
        std::fs::create_dir(&rel_wt).unwrap();
        std::fs::write(rel_wt.join(".git"), "gitdir: ../target_dir\n").unwrap();
        assert_eq!(branch_of(&rel_wt).as_deref(), Some("main"));

        // A second indirection is not followed.
        let a = root.path().join("a");
        std::fs::create_dir(&a).unwrap();
        std::fs::write(
            a.join(".git"),
            format!("gitdir: {}\n", target_dir.display()),
        )
        .unwrap();
        let b = root.path().join("b");
        std::fs::create_dir(&b).unwrap();
        std::fs::write(b.join(".git"), format!("gitdir: {}\n", a.display())).unwrap();
        assert_eq!(branch_of(&b), None);
    }

    #[test]
    fn branch_is_sanitised_and_bounded() {
        let d = repo_with_head("ref: refs/heads/a\u{202e}b\n");
        assert_eq!(branch_of(d.path()).as_deref(), Some("ab"));
        let d = repo_with_head(&format!("ref: refs/heads/{}\n", "x".repeat(300)));
        assert_eq!(
            branch_of(d.path()).unwrap().chars().count(),
            BRANCH_MAX_CHARS
        );
    }

    #[test]
    fn huge_head_is_ignored() {
        let d = repo_with_head(&format!("ref: refs/heads/{}", "x".repeat(5000)));
        assert_eq!(branch_of(d.path()), None);
    }

    #[test]
    fn gitdir_rejects_unc_and_device_targets() {
        for target in [
            r"\\attacker\share",
            r"\\.\pipe\x",
            r"\\?\GLOBALROOT\Device\X",
            r"\\?\UNC\srv\share",
        ] {
            let d = tempfile::tempdir().unwrap();
            std::fs::write(d.path().join(".git"), format!("gitdir: {target}\n")).unwrap();
            assert_eq!(branch_of(d.path()), None, "{target}");
        }
    }

    #[test]
    fn no_repo_is_none() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(branch_of(d.path()), None);
    }
}
