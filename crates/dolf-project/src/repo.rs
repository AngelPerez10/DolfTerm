//! Finds the repository of a folder, and the commit it is on.

use std::path::{Path, PathBuf};

use dolf_platform::{git, links};
use gix_hash::ObjectId;
use gix_validate::path::component;

use crate::budget::Budget;
use crate::error::{Error, Result};
use crate::files::{below, folder, plain, read};

/// Folders looked at from the one of the tab to the root of its drive.
const MAX_DEPTH: usize = 256;
/// Longest reference, or file that only says where something is.
const MAX_POINTER: u64 = 4096;
/// Longest list of packed references.
const MAX_PACKED_REFS: u64 = 32 * 1024 * 1024;
/// References that only name another one, followed from `HEAD`.
const MAX_SYMBOLIC: u32 = 5;

/// The nearest folder from `dir` up that is the root of a repository. The search ends at a link:
/// what is above it is not where `dir` really is.
pub(crate) fn root_of(dir: &Path) -> Option<&Path> {
    for folder in dir.ancestors().take(MAX_DEPTH) {
        plain(folder).ok()??;
        let Some(dot_git) = plain(&folder.join(".git")).ok()? else {
            continue;
        };
        let has_head = |d: PathBuf| matches!(plain(&d.join("HEAD")), Ok(Some(m)) if m.is_file());
        if git::git_dir(folder).is_some_and(has_head) {
            return Some(folder);
        }
        // Like git: an empty `.git` folder is not a repository, and a broken file is an error.
        if !dot_git.is_dir() {
            return None;
        }
    }
    None
}

/// Where the parts of a repository are.
pub(crate) struct Repo {
    /// The folder of the tracked files.
    pub(crate) root: PathBuf,
    /// `HEAD` and the index.
    pub(crate) own: PathBuf,
    /// Objects, references and settings: shared by every worktree.
    pub(crate) common: PathBuf,
}

impl Repo {
    pub(crate) fn open(root: &Path, budget: &Budget<'_>) -> Result<Self> {
        budget.check()?;
        let own = git::git_dir(root).ok_or(Error::Unsupported)?;
        let common = match read(&own.join("commondir"), MAX_POINTER)? {
            None => own.clone(),
            Some(text) => {
                let text = std::str::from_utf8(&text).map_err(|_| Error::Damaged)?;
                local_folder(&own.join(text.trim()), &own)?
            }
        };
        Ok(Self {
            root: root.to_path_buf(),
            own,
            common,
        })
    }

    /// The commit of `HEAD`, or `None` in a branch without commits.
    pub(crate) fn head(&self, budget: &Budget<'_>) -> Result<Option<ObjectId>> {
        let mut at = read(&self.own.join("HEAD"), MAX_POINTER)?.ok_or(Error::Damaged)?;
        for _ in 0..MAX_SYMBOLIC {
            let text = std::str::from_utf8(&at)
                .map_err(|_| Error::Damaged)?
                .trim_end();
            let Some(name) = text.strip_prefix("ref:") else {
                let id = ObjectId::from_hex(text.as_bytes());
                return id.map(Some).map_err(|_| Error::Damaged);
            };
            let name = name.trim_start();
            match self.loose_ref(name, budget)? {
                Some(next) => at = next,
                None => return self.packed_ref(name, budget),
            }
        }
        Err(Error::Damaged)
    }

    fn loose_ref(&self, name: &str, budget: &Budget<'_>) -> Result<Option<Vec<u8>>> {
        let Some((folder, file)) = name.rsplit_once('/') else {
            return Err(Error::Damaged);
        };
        if !name.starts_with("refs/") {
            return Err(Error::Damaged);
        }
        // A name that cannot be a file, or that would lead out of here, can only be packed.
        if !name.split('/').all(is_file_name) {
            return Ok(None);
        }
        match below(&self.common, folder, budget)? {
            Some(folder) => read(&folder.join(file), MAX_POINTER),
            None => Ok(None),
        }
    }

    fn packed_ref(&self, name: &str, budget: &Budget<'_>) -> Result<Option<ObjectId>> {
        budget.check()?;
        let Some(list) = read(&self.common.join("packed-refs"), MAX_PACKED_REFS)? else {
            return Ok(None);
        };
        for (n, line) in list.split(|b| *b == b'\n').enumerate() {
            budget.check_some(n)?;
            let Some((id, rest)) = line.split_at_checked(40) else {
                continue;
            };
            let found = rest
                .strip_prefix(b" ")
                .is_some_and(|n| n.trim_ascii_end() == name.as_bytes());
            if found {
                let id = ObjectId::from_hex(id);
                return id.map(Some).map_err(|_| Error::Damaged);
            }
        }
        Ok(None)
    }
}

/// `path`, if it is a folder of a drive and there is no link on the way to it. Those on the way
/// to `known`, the folder that says it, are not looked at.
pub(crate) fn local_folder(path: &Path, known: &Path) -> Result<PathBuf> {
    let path = std::path::absolute(path).map_err(|_| Error::Damaged)?;
    if !git::is_on_drive(&path) || !links::is_free_of_links(&path, known) {
        return Err(Error::Elsewhere);
    }
    folder(path)?.ok_or(Error::Damaged)
}

/// Whether `name` can only be a file or folder with that very name: not `..`, a device, a stream
/// of another file or a path.
pub(crate) fn is_file_name(name: &str) -> bool {
    gix_validate::path::component(name.into(), None, component::Options::default()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::endless;

    #[test]
    fn a_name_never_leads_elsewhere() {
        for name in [
            "", ".", "..", "a/b", r"a\b", "C:", "a:b", "NUL", "con.txt", ".git", "git~1", "a.",
            "a ",
        ] {
            assert!(!is_file_name(name), "{name:?}");
        }
        for name in ["a", ".gitignore", "año.txt", "with space", "-x"] {
            assert!(is_file_name(name), "{name:?}");
        }
    }

    #[test]
    fn the_search_ends_at_a_link_and_ignores_an_empty_git_folder() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("outer");
        std::fs::create_dir_all(outer.join(".git")).unwrap();
        std::fs::write(outer.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let inner = outer.join("inner");
        std::fs::create_dir_all(inner.join(".git")).unwrap();
        std::fs::create_dir_all(inner.join("deep")).unwrap();
        assert_eq!(root_of(&inner.join("deep")), Some(&*outer));
        // Here git stops with an error.
        std::fs::create_dir_all(outer.join("broken")).unwrap();
        std::fs::write(outer.join("broken/.git"), "nonsense").unwrap();
        assert_eq!(root_of(&outer.join("broken")), None);

        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(elsewhere.join("sub")).unwrap();
        let link = outer.join("link");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([&link, &elsewhere])
            .output()
            .unwrap();
        assert!(made.status.success());
        assert_eq!(root_of(&link.join("sub")), None);
    }

    #[test]
    fn a_reference_is_never_read_out_of_the_repository() {
        let dir = tempfile::tempdir().unwrap();
        let git = dir.path().join(".git");
        std::fs::create_dir_all(git.join("refs/heads")).unwrap();
        let id = "0123456789abcdef0123456789abcdef01234567";
        std::fs::write(dir.path().join("outside"), id).unwrap();
        for (head, expected) in [
            ("ref: refs/heads/../../../outside", Ok(None)),
            (r"ref: refs/heads/\\server\share\x", Ok(None)),
            (r"ref: \\server\share\x", Err(Error::Damaged)),
            ("ref: ../outside", Err(Error::Damaged)),
            ("ref: C:/outside", Err(Error::Damaged)),
            ("ref: refs/heads/NUL", Ok(None)),
            ("ref: refs/heads/main", Ok(None)),
            ("ref: HEAD", Err(Error::Damaged)),
            ("nonsense", Err(Error::Damaged)),
            ("", Err(Error::Damaged)),
        ] {
            std::fs::write(git.join("HEAD"), head).unwrap();
            let repo = Repo::open(dir.path(), &endless()).unwrap();
            assert_eq!(
                repo.head(&endless()).map(|h| h.map(|_| ())),
                expected,
                "{head}"
            );
        }
        // One that names itself ends too.
        std::fs::write(git.join("HEAD"), "ref: refs/heads/a").unwrap();
        std::fs::write(git.join("refs/heads/a"), "ref: refs/heads/a").unwrap();
        let repo = Repo::open(dir.path(), &endless()).unwrap();
        assert_eq!(repo.head(&endless()), Err(Error::Damaged));
    }

    #[test]
    fn what_a_worktree_shares_is_only_a_folder_of_a_drive() {
        let dir = tempfile::tempdir().unwrap();
        let git = dir.path().join(".git");
        std::fs::create_dir_all(git.join("shared")).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        // The reason tells a path that is refused from one that was looked for.
        for (to, expected) in [
            ("shared\n", Ok(())),
            ("missing", Err(Error::Damaged)),
            (r"\\server\share", Err(Error::Elsewhere)),
            ("//server/share", Err(Error::Elsewhere)),
            (r"\\?\UNC\server\share", Err(Error::Elsewhere)),
            (r"\\.\pipe\x", Err(Error::Elsewhere)),
        ] {
            std::fs::write(git.join("commondir"), to).unwrap();
            let open = Repo::open(dir.path(), &endless()).map(|_| ());
            assert_eq!(open, expected, "{to}");
        }
    }
}
