//! What a repository says that is somewhere else: out of this computer, or behind a link.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dolf_project::{Changes, Lines, Project};

use crate::repo::{Repo, junction};

#[test]
fn nothing_leads_out_of_this_computer() {
    // Each one is alone with a file that says where something is.
    let cases: [(&str, &str, bool); 10] = [
        (
            ".git/objects/info/alternates",
            r"\\server.invalid\share",
            false,
        ),
        (
            ".git/objects/info/alternates",
            "//server.invalid/share\n",
            false,
        ),
        (
            ".git/objects/info/alternates",
            r"\\?\UNC\server.invalid\share",
            false,
        ),
        (".git/commondir", r"\\server.invalid\share", false),
        (
            ".git/config",
            "[core]\nworktree = //server.invalid/share",
            false,
        ),
        (
            ".git/config",
            "[core]\nattributesFile = //server.invalid/share/x",
            true,
        ),
        (
            ".git/config",
            "[include]\npath = //server.invalid/share/x",
            true,
        ),
        (
            ".git/config",
            "[includeIf \"gitdir:/\"]\npath = \\\\\\\\server.invalid\\\\share",
            true,
        ),
        (
            ".git/HEAD",
            r"ref: refs/heads/\\server.invalid\share\x",
            true,
        ),
        (
            ".gitattributes",
            "[attr]x filter=\\\\server.invalid\\x",
            true,
        ),
    ];
    for (file, text, readable) in cases {
        let repo = Repo::with(&[("a", "1\n")]);
        repo.write(file, text);
        repo.write("a", "2\n");
        let start = Instant::now();
        let changes = repo.changes();
        // Asking for a server that does not exist may take seconds, or nothing at all: what
        // refuses the path is checked by `a_path_that_is_not_of_a_drive_is_never_used`.
        assert!(start.elapsed() < Duration::from_secs(1), "{file}: {text}");
        assert_eq!(changes.is_some(), readable, "{file}: {text}");
    }
    let repo = Repo::with(&[("a", "1\n")]);
    let other = repo.outside().join("other");
    fs::create_dir(&other).unwrap();
    for to in [
        r"\\server.invalid\share\.git",
        "//server.invalid/share",
        r"\\.\pipe\x",
    ] {
        fs::write(other.join(".git"), format!("gitdir: {to}\n")).unwrap();
        let project = repo.read_in(&other);
        assert_eq!((project.root, project.changes), (None, None), "{to}");
        let share = Path::new(r"\\server.invalid\share");
        assert_eq!(repo.read_in(share), Project::default());
    }
}

#[test]
fn no_link_is_crossed() {
    for linked in [".git", ".git/objects", ".git/refs", ".git/objects/pack"] {
        let repo = Repo::with(&[("a", "1\n")]);
        repo.git(&["repack", "-q", "-a", "-d"]);
        fs::create_dir_all(repo.path(linked)).unwrap();
        let elsewhere = repo.outside().join("elsewhere");
        fs::rename(repo.path(linked), &elsewhere).unwrap();
        let _link = junction(&repo.path(linked), &elsewhere);
        assert_eq!(repo.changes(), None, "{linked}");
    }
    // Among the files, what is behind it is not known.
    let repo = Repo::with(&[("a", "1\n"), ("dir/b", "1\n")]);
    let elsewhere = repo.outside().join("elsewhere");
    fs::rename(repo.path("dir"), &elsewhere).unwrap();
    let _link = junction(&repo.path("dir"), &elsewhere);
    repo.write("a", "2\n");
    let changes = repo.changes().unwrap();
    assert!(changes.is_partial() && changes.files == 1);
    assert_eq!(repo.read_in(&repo.path("dir")).root, None);
}

/// The four things of a repository that may be in another folder, each one in a repository of its
/// own that needs it: what to read, the file that says where it is and what it says before that,
/// and the folder where it really is with what is added to it.
struct Pointer {
    repo: Repo,
    folder: PathBuf,
    file: PathBuf,
    before: &'static str,
    place: PathBuf,
    rest: &'static str,
}

fn pointers() -> [Pointer; 4] {
    let with = |folder: &str, file: &str, before, rest| {
        let repo = Repo::with(&[("a", "1\n")]);
        repo.write("a", "2\n");
        let place = repo.outside().join("place");
        fs::create_dir(&place).unwrap();
        Pointer {
            folder: repo.outside().join(folder),
            file: repo.outside().join(file),
            repo,
            before,
            place,
            rest,
        }
    };
    let alternates = with("repo", "repo/.git/objects/info/alternates", "", "/objects");
    let moved = alternates.place.join("objects");
    fs::rename(alternates.repo.path(".git/objects"), moved).unwrap();
    fs::create_dir_all(alternates.repo.path(".git/objects/info")).unwrap();

    let common = with("repo", "repo/.git/commondir", "", "/common");
    fs::create_dir(common.place.join("common")).unwrap();
    for shared in ["objects", "refs"] {
        let moved = common.place.join("common").join(shared);
        fs::rename(common.repo.path(".git").join(shared), moved).unwrap();
    }

    let own = with("other", "other/.git", "gitdir: ", "/own");
    fs::create_dir(&own.folder).unwrap();
    fs::write(own.folder.join("a"), "2\n").unwrap();
    fs::rename(own.repo.path(".git"), own.place.join("own")).unwrap();

    let attributes = with("repo", "home/.gitconfig", "[core]\nattributesFile = ", "/x");
    fs::write(attributes.place.join("x"), "a -diff\n").unwrap();
    [alternates, common, own, attributes]
}

impl Pointer {
    /// What is read if the file says that the place is at `path`.
    fn read(&self, path: &str) -> Option<Changes> {
        let text = format!("{}{}{}\n", self.before, path.replace('\\', "/"), self.rest);
        fs::write(&self.file, text).unwrap();
        self.repo.read_in(&self.folder).changes
    }

    /// Checks that a place that can be read is used if it is at `fine`, and not if at `refused`.
    fn check(&self, fine: &str, refused: &str) {
        let changed = |added, removed| Changes {
            files: 1,
            lines: Some(Lines { added, removed }),
        };
        let is_attributes = self.rest == "/x";
        // The attributes say that the file has no lines. Without them it does.
        let used = if is_attributes {
            changed(0, 0)
        } else {
            changed(1, 1)
        };
        let not_used = is_attributes.then_some(changed(1, 1));
        assert_eq!(self.read(fine), Some(used), "{}: {fine}", self.rest);
        assert_eq!(self.read(refused), not_used, "{}: {refused}", self.rest);
    }
}

/// `//./C:/x` is the folder `C:/x`, that can be opened as any other: if something is not read, it
/// is because the path was refused.
#[test]
fn a_path_that_is_not_of_a_drive_is_never_used() {
    for pointer in pointers() {
        let place = pointer.place.to_str().unwrap();
        let device = format!(r"\\.\{place}");
        assert!(fs::read_dir(&device).is_ok(), "the path does work");
        pointer.check(place, &device);
    }
    let repo = Repo::with(&[("a", "1\n")]);
    assert!(repo.read_in(repo.root()).root.is_some());
    let device = PathBuf::from(format!(r"\\.\{}", repo.root().display()));
    assert!(fs::read(device.join("a")).is_ok(), "the path does work");
    assert_eq!(repo.read_in(&device), Project::default());
}

#[test]
fn nor_one_with_a_link_on_the_way() {
    for pointer in pointers() {
        let link = pointer.repo.outside().join("link");
        let _link = junction(&link, &pointer.place);
        pointer.check(pointer.place.to_str().unwrap(), link.to_str().unwrap());
    }
}

#[test]
fn whoever_works_behind_a_link_reads_the_same() {
    let lib = Repo::with(&[("lib", "1\n")]);
    let repo = Repo::with(&[("a", "1\n"), ("Cargo.toml", "")]);
    let link = repo.outside().join("link");
    let _link = junction(&link, repo.outside());
    let behind = link.join("repo");
    // Made from there, as whoever works there would.
    let from = lib.root().to_str().unwrap();
    repo.git_in(&behind, &["submodule", "--quiet", "add", from, "sub"]);
    repo.git_in(&behind, &["commit", "-q", "-m", "sub"]);
    repo.git_in(&behind, &["worktree", "add", "-q", "../tree"]);
    for (folder, file) in [("repo", "a"), ("repo/sub", "lib"), ("tree", "a")] {
        let folder = link.join(folder);
        fs::write(folder.join(file), "2\n3\n").unwrap();
        let project = repo.read_in(&folder);
        assert_eq!(project.root.as_deref(), Some(&*folder));
        assert_eq!(
            repo.same_as_git_in(&folder),
            (1, 2, 1),
            "{}",
            folder.display()
        );
    }
    // The link itself is where the search for the repository ends.
    let _inside = junction(&repo.path("inside"), &repo.outside().join("tree"));
    assert_eq!(repo.read_in(&repo.path("inside")).root, None);
}
