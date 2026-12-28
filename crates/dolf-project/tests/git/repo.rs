//! A temporary repository, with its own settings and nothing of the user.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use dolf_project::{Changes, Limits, Lines, Project, UserFiles, read};

pub(crate) struct Repo {
    /// With the home of its user and the repository inside.
    dir: tempfile::TempDir,
    root: PathBuf,
}

/// A link to a folder, that needs no permission. It has to go before what it leads to: see
/// [`Junction`].
pub(crate) fn junction(at: &Path, to: &Path) -> Junction {
    // `mklink` takes a `/` for an option.
    let at: PathBuf = at.components().collect();
    let made = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([&at, to])
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{error}{}", at.display());
    Junction(at)
}

/// Takes the link away, and not what is behind it, even if the test fails.
pub(crate) struct Junction(PathBuf);

impl Drop for Junction {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

/// The content of an index with these entries: mode, id in hexadecimal and path.
pub(crate) fn index_of(entries: &mut [(u32, &str, String)]) -> Vec<u8> {
    entries.sort_by(|a, b| a.2.as_bytes().cmp(b.2.as_bytes()));
    let mut index = b"DIRC\0\0\0\x02".to_vec();
    index.extend(u32::try_from(entries.len()).unwrap().to_be_bytes());
    for (mode, id, path) in entries {
        let mut entry = vec![0; 24];
        entry.extend(mode.to_be_bytes());
        entry.extend([0; 12]);
        entry.extend((0..20).map(|n| u8::from_str_radix(&id[2 * n..2 * n + 2], 16).unwrap()));
        entry.extend(u16::try_from(path.len().min(0xfff)).unwrap().to_be_bytes());
        entry.extend(path.as_bytes());
        entry.resize((entry.len() + 8) & !7, 0);
        index.extend(entry);
    }
    index.extend([0; 20]);
    index
}

/// A run of git that everything else depends on.
fn done(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

impl Repo {
    /// An empty one, in the branch `main`.
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("home")).unwrap();
        let root = dir.path().join("repo");
        fs::create_dir(&root).unwrap();
        let repo = Self { dir, root };
        repo.user_config("");
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    /// One with these files committed.
    pub(crate) fn with(files: &[(&str, &str)]) -> Self {
        let repo = Self::new();
        for (path, text) in files {
            repo.write(path, text);
        }
        repo.commit();
        repo
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// The folder where everything is.
    pub(crate) fn outside(&self) -> &Path {
        self.dir.path()
    }

    pub(crate) fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    /// The settings of the user of git, over the least it needs.
    pub(crate) fn user_config(&self, text: &str) {
        let least = "[user]\nname = Test\nemail = test@example.com\n\
                     [protocol \"file\"]\nallow = always\n";
        fs::write(
            self.dir.path().join("home/.gitconfig"),
            format!("{least}{text}"),
        )
        .unwrap();
    }

    pub(crate) fn user(&self) -> UserFiles {
        UserFiles::in_folders(None, Some(&self.dir.path().join("home")))
    }

    pub(crate) fn try_git_in(&self, folder: &Path, args: &[&str]) -> Output {
        let home = self.dir.path().join("home");
        let mut git = Command::new("git");
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                git.env_remove(name);
            }
        }
        git.current_dir(folder)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", home.join(".gitconfig"))
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("LC_ALL", "C")
            .env("HOME", &home)
            .env_remove("XDG_CONFIG_HOME")
            .output()
            .unwrap()
    }

    pub(crate) fn git_in(&self, folder: &Path, args: &[&str]) -> String {
        done(&self.try_git_in(folder, args))
    }

    pub(crate) fn git(&self, args: &[&str]) -> String {
        self.git_in(&self.root, args)
    }

    pub(crate) fn write(&self, path: &str, text: impl AsRef<[u8]>) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub(crate) fn remove(&self, path: &str) {
        fs::remove_file(self.path(path)).unwrap();
    }

    /// Changes when `path` was modified, and nothing else.
    pub(crate) fn touch(&self, path: &str, ago: Duration) {
        let file = fs::File::options()
            .write(true)
            .open(self.path(path))
            .unwrap();
        file.set_modified(SystemTime::now() - ago).unwrap();
    }

    pub(crate) fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", "a commit"]);
    }

    pub(crate) fn read_with(&self, folder: &Path, limits: &Limits) -> Project {
        read(folder, &self.user(), limits, &AtomicBool::new(false)).unwrap()
    }

    /// What is read of `folder`, with time enough for a busy computer.
    pub(crate) fn read_in(&self, folder: &Path) -> Project {
        let limits = Limits {
            time: Duration::from_mins(1),
            ..Limits::default()
        };
        self.read_with(folder, &limits)
    }

    /// What is read of `folder` in one second, checking that it ends soon after. It should be
    /// some hundredths; the rest is for a busy computer.
    pub(crate) fn read_soon(&self, folder: &Path) -> Project {
        let limits = Limits {
            time: Duration::from_secs(1),
            ..Limits::default()
        };
        let start = Instant::now();
        let project = self.read_with(folder, &limits);
        let spent = start.elapsed();
        assert!(spent < Duration::from_secs(3), "it took {spent:?}");
        project
    }

    /// Cancels a reading without limit of time after `wait`, and checks that it ends soon. It
    /// may have finished before.
    pub(crate) fn cancel_soon(&self, folder: &Path, wait: Duration) {
        let limits = Limits {
            time: Duration::from_mins(1),
            ..Limits::default()
        };
        let (user, stop) = (self.user(), AtomicBool::new(false));
        std::thread::scope(|scope| {
            let reading = scope.spawn(|| read(folder, &user, &limits, &stop));
            std::thread::sleep(wait);
            stop.store(true, Ordering::Relaxed);
            let since = Instant::now();
            let _ = reading.join().unwrap();
            let spent = since.elapsed();
            assert!(spent < Duration::from_secs(1), "it took {spent:?}");
        });
    }

    pub(crate) fn changes(&self) -> Option<Changes> {
        self.read_in(&self.root).changes
    }

    /// What git says of `folder`.
    pub(crate) fn git_changes(&self, folder: &Path) -> Changes {
        parse(&self.git_in(folder, &["diff", "--shortstat", "HEAD"]))
    }

    /// Checks that both say the same, and returns it as (files, added, removed).
    #[track_caller]
    pub(crate) fn same_as_git(&self) -> (u32, u32, u32) {
        self.same_as_git_in(&self.root)
    }

    #[track_caller]
    pub(crate) fn same_as_git_in(&self, folder: &Path) -> (u32, u32, u32) {
        // First, since git may write the index.
        let ours = self.read_in(folder).changes;
        let theirs = self.git_changes(folder);
        assert_eq!(ours, Some(theirs), "ours and the one of git");
        let lines = theirs.lines.unwrap();
        (theirs.files, lines.added, lines.removed)
    }
}

/// Reads ` 2 files changed, 1 insertion(+), 3 deletions(-)`.
fn parse(shortstat: &str) -> Changes {
    let mut lines = Lines::default();
    let mut files = 0;
    for part in shortstat.trim().split(", ").filter(|p| !p.is_empty()) {
        let (count, what) = part.split_once(' ').unwrap();
        let count = count.parse().unwrap();
        match what {
            _ if what.starts_with("file") => files = count,
            _ if what.starts_with("insertion") => lines.added = count,
            _ if what.starts_with("deletion") => lines.removed = count,
            _ => panic!("unknown: {what}"),
        }
    }
    Changes {
        files,
        lines: Some(lines),
    }
}
