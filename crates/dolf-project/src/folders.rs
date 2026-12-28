//! What there is on disk where the index says there is a file.
//!
//! Each folder is listed once instead of asking for each file: that takes a tenth of the time.
//! The listing of a file that another program keeps open may be a moment behind (NTFS brings it
//! up to date when it is closed), as with `core.fscache` in Git for Windows.

use std::collections::HashMap;
use std::fs::Metadata;
use std::path::{Path, PathBuf};

use crate::files::is_here;
use crate::index::{Time, time_of};
use crate::repo::is_file_name;

/// Things listed of all the open folders. Past them each file is asked for: listing the
/// untracked ones has no end.
const MAX_LISTED: usize = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    Nothing,
    File {
        size: u64,
        modified: Time,
        /// Its content is on this computer.
        here: bool,
    },
    Link,
    Folder,
    /// It cannot be known without following a link or downloading something.
    Unknown,
}

impl Found {
    fn new(meta: &Metadata) -> Self {
        if meta.is_symlink() {
            Self::Link
        } else if meta.is_dir() {
            if is_here(meta) {
                Self::Folder
            } else {
                Self::Unknown
            }
        } else {
            Self::File {
                size: meta.len(),
                modified: time_of(meta),
                here: is_here(meta),
            }
        }
    }

    fn at(path: &Path) -> Self {
        match std::fs::symlink_metadata(path) {
            Ok(meta) => Self::new(&meta),
            Err(e) if is_missing(&e) => Self::Nothing,
            Err(_) => Self::Unknown,
        }
    }
}

fn is_missing(error: &std::io::Error) -> bool {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    matches!(error.kind(), NotFound | NotADirectory)
}

enum Inside {
    Listed(HashMap<String, Found>),
    /// Too long to list.
    Asked,
    /// The same for whatever is looked for in it.
    All(Found),
}

struct Folder {
    /// Length of its path in [`Folders::open`], with the last `/`.
    len: usize,
    path: PathBuf,
    inside: Inside,
}

impl Folder {
    /// `room` is how many things may be listed.
    fn new(len: usize, path: PathBuf, what: Found, room: usize) -> Self {
        let inside = match what {
            Found::Folder => list(&path, room),
            Found::Nothing | Found::File { .. } => Inside::All(Found::Nothing),
            // What is behind a link is not looked at.
            Found::Link | Found::Unknown => Inside::All(Found::Unknown),
        };
        Self { len, path, inside }
    }

    fn listed(&self) -> usize {
        match &self.inside {
            Inside::Listed(names) => names.len(),
            _ => 0,
        }
    }

    fn find(&self, name: &str) -> Found {
        match &self.inside {
            Inside::All(found) => *found,
            _ if !is_file_name(name) => Found::Unknown,
            // Not in the list: its name may differ in case, which only Windows can tell.
            Inside::Listed(names) => match names.get(name) {
                Some(found) => *found,
                None => Found::at(&self.path.join(name)),
            },
            Inside::Asked => Found::at(&self.path.join(name)),
        }
    }
}

fn list(path: &Path, room: usize) -> Inside {
    let entries = match std::fs::read_dir(path) {
        Ok(entries) => entries,
        Err(e) if is_missing(&e) => return Inside::All(Found::Nothing),
        Err(_) => return Inside::All(Found::Unknown),
    };
    let mut names = HashMap::new();
    for entry in entries {
        if names.len() == room {
            return Inside::Asked;
        }
        // Of the entry itself, never of what a link points to.
        let Ok((entry, meta)) = entry.and_then(|e| e.metadata().map(|m| (e, m))) else {
            return Inside::Asked;
        };
        if let Ok(name) = entry.file_name().into_string() {
            names.insert(name, Found::new(&meta));
        }
    }
    Inside::Listed(names)
}

/// Looks for files in the order of the index, keeping only the folders of the last one.
pub(crate) struct Folders {
    open: String,
    levels: Vec<Folder>,
}

impl Folders {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            open: String::new(),
            levels: vec![Folder::new(
                0,
                root.to_path_buf(),
                Found::at(root),
                MAX_LISTED,
            )],
        }
    }

    /// What there is at `path`, with `/` and from the root.
    pub(crate) fn find(&mut self, path: &[u8]) -> Found {
        let Ok(path) = std::str::from_utf8(path) else {
            return Found::Unknown;
        };
        let name_at = path.rfind('/').map_or(0, |at| at + 1);
        let (folder, name) = path.split_at(name_at);
        while self.levels.len() > 1 && !folder.starts_with(self.open.as_str()) {
            self.levels.pop();
            self.open.truncate(self.levels.last().map_or(0, |l| l.len));
        }
        for part in folder[self.open.len()..].split_terminator('/') {
            let Some(last) = self.levels.last() else {
                return Found::Unknown;
            };
            let what = last.find(part);
            let path = last.path.join(part);
            self.open.push_str(part);
            self.open.push('/');
            let listed: usize = self.levels.iter().map(Folder::listed).sum();
            let room = MAX_LISTED.saturating_sub(listed);
            self.levels
                .push(Folder::new(self.open.len(), path, what, room));
        }
        self.levels.last().map_or(Found::Unknown, |l| l.find(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn size(found: Found) -> Option<u64> {
        match found {
            Found::File { size, .. } => Some(size),
            _ => None,
        }
    }

    #[test]
    fn finds_what_there_is_in_any_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("a/b/c")).unwrap();
        for (file, text) in [("a/x", "1"), ("a/b/x", "22"), ("a/b/c/x", "333"), ("z", "")] {
            fs::write(root.join(file), text).unwrap();
        }
        let mut folders = Folders::new(root);
        for _ in 0..2 {
            assert_eq!(size(folders.find(b"a/b/c/x")), Some(3));
            assert_eq!(size(folders.find(b"a/b/x")), Some(2));
            assert_eq!(folders.find(b"a/b/missing"), Found::Nothing);
            assert_eq!(folders.find(b"a/b/missing/more/x"), Found::Nothing);
            assert_eq!(folders.find(b"a/x/below-a-file"), Found::Nothing);
            assert_eq!(folders.find(b"a/b"), Found::Folder);
            assert_eq!(size(folders.find(b"a/X")), Some(1), "another case");
            assert_eq!(size(folders.find(b"ab")), None);
            assert_eq!(size(folders.find(b"z")), Some(0));
        }
    }

    #[test]
    fn a_path_never_leaves_the_folder_nor_crosses_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        fs::create_dir_all(root.join("a")).unwrap();
        fs::create_dir_all(dir.path().join("out")).unwrap();
        fs::write(dir.path().join("out/secret"), "x").unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([root.join("link"), dir.path().join("out")])
            .output()
            .unwrap();
        assert!(made.status.success());
        let mut folders = Folders::new(&root);
        for path in [
            "../out/secret",
            "a/../../out/secret",
            "link/secret",
            r"\\server\share\x",
            "//server/share/x",
            r"a\..\x",
            "C:/Windows/win.ini",
            "C:x",
            "NUL",
            "a/CON",
            "a/x:stream",
            "./a",
            "a//x",
            "/x",
            ".git/HEAD",
        ] {
            assert_eq!(folders.find(path.as_bytes()), Found::Unknown, "{path}");
        }
        assert_eq!(folders.find(b"link"), Found::Link);
        assert_eq!(folders.find(b"a/\xff"), Found::Unknown);
    }
}
