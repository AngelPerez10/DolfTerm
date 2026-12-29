//! Bounded, process-free reader of the current git branch (security rule S23).

use crate::fsutil::read_bounded;
use crate::links;
use std::path::{Component, Path, PathBuf, Prefix};

/// Maximum bytes read from `HEAD` or from a `.git` indirection file.
pub const GIT_HEAD_MAX_BYTES: u64 = 4096;
/// Maximum characters kept from a branch name.
pub const BRANCH_MAX_CHARS: usize = 128;

/// Whether `c` reorders or hides text, or ends a line: those of `Default_Ignorable_Code_Point`,
/// but the two that choose how an emoji is drawn (U+FE0E and U+FE0F), and the two separators.
/// It is the same as in `dolf-term`, which does not depend on this crate: a test of `dolf-app`
/// compares both.
#[must_use]
pub const fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0D}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// Whether `path` is absolute and starts at a drive letter. A UNC path (`\\server\share`, which
/// sends the user's NTLM hash) and a device path (`\\.\pipe\x`, `\\?\GLOBALROOT\..`) do not.
#[must_use]
pub fn is_on_drive(path: &Path) -> bool {
    path.is_absolute()
        && matches!(
            path.components().next(),
            Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        )
}

/// What `path` itself is, without following it; `None` if it is a link (a symbolic link, a
/// junction or a mount point: a name-surrogate reparse point, whose target could be
/// `\\server\share`, which the drive-letter rule exists to avoid) or cannot be read.
///
/// Other reparse points, such as `OneDrive`'s cloud files, redirect to no other path and are
/// read as usual. Only the last component is checked: a link among the ancestors of `path` is
/// still followed (for a `gitdir:` target, [`links::is_free_of_links`] looks at them first), and
/// so is one swapped in between this check and the open (see D61).
fn not_link(path: &Path) -> Option<std::fs::Metadata> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    (!meta.file_type().is_symlink()).then_some(meta)
}

/// Resolves the git directory of `folder`: `.git` itself when it is a folder, or the target of its
/// `gitdir:` line when it is a file (exactly one indirection, absolute result required). The
/// folder, `.git`, the `gitdir:` target and the folders on the way to it must not be links; those
/// on the way to `folder` itself are not looked at.
#[must_use]
pub fn git_dir(folder: &Path) -> Option<PathBuf> {
    if !not_link(folder)?.is_dir() {
        return None;
    }
    let dot_git = folder.join(".git");
    let meta = not_link(&dot_git)?;
    if meta.is_dir() {
        return Some(dot_git);
    }
    if !meta.is_file() {
        return None;
    }
    let text = read_bounded(&dot_git, GIT_HEAD_MAX_BYTES).ok()??;
    let target = target_of(folder, &text)?;
    if !links::is_free_of_links(&target, folder) {
        return None;
    }
    not_link(&target)?.is_dir().then_some(target)
}

/// Where the text of the `.git` file of `folder` leads, if that is on a drive. Nothing is opened.
fn target_of(folder: &Path, text: &str) -> Option<PathBuf> {
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    if target.is_empty() {
        return None;
    }
    // A relative target with `..` reaching another local HEAD is deliberate (worktrees and
    // submodules); it only discloses a sanitised branch name.
    let target = std::path::absolute(folder.join(target)).ok()?;
    is_on_drive(&target).then_some(target)
}

fn sanitise(raw: &str) -> Option<String> {
    let name: String = raw
        .chars()
        .filter(|c| !c.is_control() && !is_hidden(*c))
        .take(BRANCH_MAX_CHARS)
        .collect();
    let name = name.trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// The current branch of the repository in `folder`, or the first 7 characters of the commit for a
/// detached `HEAD`. Returns `None` for anything else, including any read failure and a
/// folder, `.git`, `gitdir:` target or `HEAD` that is a link (a symbolic link or a junction).
#[must_use]
pub fn branch_of(folder: &Path) -> Option<String> {
    let head_path = git_dir(folder)?.join("HEAD");
    if !not_link(&head_path)?.is_file() {
        return None;
    }
    let head = read_bounded(&head_path, GIT_HEAD_MAX_BYTES).ok()??;
    let line = head.lines().next()?.trim();
    let branch = line.strip_prefix("ref:").map(str::trim_start);
    if let Some(branch) = branch.and_then(|name| name.strip_prefix("refs/heads/")) {
        // What a repository with `reftable` references leaves here: the branch is elsewhere.
        return sanitise(branch).filter(|b| b != ".invalid");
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
    fn a_reference_may_have_any_space_before_it() {
        for head in ["ref:refs/heads/x\n", "ref:  \trefs/heads/x \n"] {
            let d = repo_with_head(head);
            assert_eq!(branch_of(d.path()).as_deref(), Some("x"), "{head:?}");
        }
    }

    #[test]
    fn nothing_hidden_is_left_in_a_branch() {
        for hidden in [
            '\u{ad}',
            '\u{34f}',
            '\u{2028}',
            '\u{2061}',
            '\u{3164}',
            '\u{e0041}',
        ] {
            let d = repo_with_head(&format!("ref: refs/heads/a{hidden}b\n"));
            assert_eq!(branch_of(d.path()).as_deref(), Some("ab"), "{hidden:?}");
        }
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
    fn a_target_out_of_a_drive_is_refused_before_it_is_looked_at() {
        let of = |target: &str| target_of(Path::new(r"C:\repo"), &format!("gitdir: {target}\n"));
        assert_eq!(of("../other/.git"), Some(r"C:\other\.git".into()));
        assert_eq!(of("D:/other/.git"), Some(r"D:\other\.git".into()));
        for target in [
            "",
            r"\\attacker\share",
            "//attacker/share",
            r"\\?\UNC\srv\share",
            r"\\.\pipe\x",
            r"\\.\C:\other\.git",
            r"\\?\GLOBALROOT\Device\X",
        ] {
            assert_eq!(of(target), None, "{target}");
        }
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

    /// Creates the directory junction `link` → `target` (`mklink /J` needs no privilege);
    /// `false` if the system refused.
    fn junction(link: &Path, target: &Path) -> bool {
        std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    #[test]
    fn reparse_points_are_never_followed() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::write(repo.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(branch_of(&repo).as_deref(), Some("main"));

        // The folder itself is a junction (it could point at `\\server\share`).
        let linked_folder = root.path().join("linked_folder");
        assert!(junction(&linked_folder, &repo), "mklink /J failed");
        assert_eq!(branch_of(&linked_folder), None, "folder junction followed");

        // `.git` is a junction.
        let dot_git_link = root.path().join("dot_git_link");
        std::fs::create_dir(&dot_git_link).unwrap();
        assert!(junction(&dot_git_link.join(".git"), &repo.join(".git")));
        assert_eq!(branch_of(&dot_git_link), None, ".git junction followed");

        // The `gitdir:` target is a junction.
        let target_link = root.path().join("target_link");
        assert!(junction(&target_link, &repo.join(".git")));
        let wt = root.path().join("wt");
        std::fs::create_dir(&wt).unwrap();
        std::fs::write(
            wt.join(".git"),
            format!("gitdir: {}\n", target_link.display()),
        )
        .unwrap();
        assert_eq!(branch_of(&wt), None, "gitdir junction followed");

        // A folder on the way to the target is a junction.
        let through = format!("gitdir: {}\n", linked_folder.join(".git").display());
        std::fs::write(wt.join(".git"), through).unwrap();
        assert_eq!(branch_of(&wt), None, "junction on the way followed");
        // Whoever works below that junction is already past it.
        std::fs::create_dir(repo.join("sub")).unwrap();
        std::fs::write(repo.join("sub/.git"), "gitdir: ../.git\n").unwrap();
        let inside = branch_of(&linked_folder.join("sub"));
        assert_eq!(inside.as_deref(), Some("main"));

        // `HEAD` (or a `.git` file) as a file symlink needs Developer Mode or admin rights:
        // checked only where the system lets the test create one.
        let head_link = root.path().join("head_link");
        std::fs::create_dir_all(head_link.join(".git")).unwrap();
        let real_head = repo.join(".git").join("HEAD");
        if std::os::windows::fs::symlink_file(&real_head, head_link.join(".git").join("HEAD"))
            .is_ok()
        {
            assert_eq!(branch_of(&head_link), None, "HEAD symlink followed");
        }
    }

    #[test]
    fn a_reftable_repository_has_no_branch_to_show() {
        let d = repo_with_head("ref: refs/heads/.invalid\n");
        assert_eq!(branch_of(d.path()), None);
    }

    #[test]
    fn no_repo_is_none() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(branch_of(d.path()), None);
    }
}
