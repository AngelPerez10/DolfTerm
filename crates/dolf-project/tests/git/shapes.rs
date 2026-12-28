//! Repositories that are not a folder with `.git` in a branch.

use std::fs;

use dolf_project::{Changes, Language, Lines, Project};

use crate::repo::Repo;

#[test]
fn before_the_first_commit_everything_is_new() {
    let repo = Repo::new();
    assert_eq!(
        repo.changes(),
        Some(Changes {
            files: 0,
            lines: Some(Lines::default())
        })
    );
    repo.write("a", "1\n2\n");
    repo.write("untracked", "1\n");
    repo.git(&["add", "a"]);
    // Here `git diff HEAD` fails: there is no `HEAD`.
    let lines = Some(Lines {
        added: 2,
        removed: 0,
    });
    assert_eq!(repo.changes(), Some(Changes { files: 1, lines }));
    assert_eq!(repo.read_in(repo.root()).branch.as_deref(), Some("main"));
}

#[test]
fn detached_and_with_packed_references() {
    let repo = Repo::with(&[("a", "1\n")]);
    repo.write("a", "2\n");
    repo.commit();
    repo.git(&["checkout", "-q", "--detach", "HEAD~1"]);
    repo.write("a", "1\n2\n");
    assert_eq!(repo.same_as_git(), (1, 1, 0));
    let id = repo.git(&["rev-parse", "HEAD"]);
    assert_eq!(repo.read_in(repo.root()).branch.as_deref(), Some(&id[..7]));

    repo.git(&["checkout", "-q", "-f", "main"]);
    repo.git(&["checkout", "-q", "-b", "folder/of/branches"]);
    repo.git(&["pack-refs", "--all"]);
    assert!(!repo.path(".git/refs/heads/folder").exists());
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    repo.write("a", "3\n");
    assert_eq!(repo.same_as_git(), (1, 1, 1));
    // The loose one goes first.
    repo.commit();
    assert_eq!(repo.same_as_git(), (0, 0, 0));
}

#[test]
fn packed_objects() {
    let repo = Repo::new();
    let mut text = String::new();
    for n in 0..40 {
        text += &format!("this is the line number {n} of a file that grows\n");
        repo.write("a.txt", &text);
        repo.write(&format!("dir{}/b{n}", n % 5), &text);
        repo.commit();
    }
    repo.git(&["repack", "-q", "-a", "-d", "-f", "--depth=50"]);
    repo.git(&["prune-packed"]);
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    for n in 0..40 {
        repo.write(&format!("dir{}/b{n}", n % 5), format!("{text}more\n"));
    }
    assert_eq!(repo.same_as_git().0, 40);
    // Another one on top, and with the commits that git keeps apart.
    repo.commit();
    repo.git(&["repack", "-q", "-d"]);
    repo.git(&["commit-graph", "write"]);
    repo.git(&["multi-pack-index", "write"]);
    repo.write("a.txt", "x\n");
    assert_eq!(repo.same_as_git(), (1, 1, 40));
}

#[test]
fn objects_borrowed_from_another_repository() {
    let repo = Repo::with(&[("a", "1\n"), ("dir/b", "2\n")]);
    repo.git(&["repack", "-q", "-a", "-d"]);
    let clone = repo.outside().join("clone");
    let to = clone.to_str().unwrap();
    repo.git(&["clone", "-q", "--shared", ".", to]);
    assert!(clone.join(".git/objects/info/alternates").exists());
    fs::write(clone.join("dir/b"), "2\n3\n").unwrap();
    assert_eq!(repo.same_as_git_in(&clone), (1, 1, 0));
}

#[test]
fn an_object_that_is_not_here_is_not_fetched() {
    let repo = Repo::with(&[("a", "1\n"), ("dir/b", "2\n")]);
    repo.git(&["config", "uploadpack.allowFilter", "true"]);
    let clone = repo.outside().join("clone");
    let from = format!(
        "file:///{}",
        repo.root().to_str().unwrap().replace('\\', "/")
    );
    let to = clone.to_str().unwrap();
    repo.git(&[
        "clone",
        "-q",
        "--filter=blob:none",
        "--no-checkout",
        &from,
        to,
    ]);
    // Without an index nothing is tracked: everything went, but not what it had.
    let gone = Changes {
        files: 2,
        lines: None,
    };
    assert_eq!(repo.read_in(&clone).changes, Some(gone));
    let missing = ["cat-file", "--batch-check", "--batch-all-objects"];
    let objects = repo.git_in(&clone, &missing);
    assert!(!objects.contains("blob"), "{objects}");
    repo.git_in(&clone, &["checkout", "-q", "main"]);
    fs::write(clone.join("a"), "2\n").unwrap();
    assert_eq!(repo.same_as_git_in(&clone), (1, 1, 1));
}

#[test]
fn symbolic_links() {
    // As Git for Windows leaves them: a file with the target.
    let repo = Repo::with(&[("to", "1\n"), ("other", "1\n")]);
    repo.git(&["config", "core.symlinks", "false"]);
    let id = repo.git(&["rev-parse", "HEAD:to"]);
    let entry = format!("120000,{},link", id.trim());
    repo.git(&["update-index", "--add", "--cacheinfo", &entry]);
    repo.write("link", "1\n");
    assert_eq!(repo.same_as_git(), (1, 1, 0));
    repo.git(&["commit", "-q", "-m", "x"]);
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    repo.write("link", "other");
    assert_eq!(repo.same_as_git(), (1, 1, 1));
    // Real ones, only where Windows lets this user make them.
    repo.remove("link");
    if std::os::windows::fs::symlink_file(r"dir\to", repo.path("link")).is_ok() {
        repo.git(&["config", "core.symlinks", "true"]);
        assert_eq!(repo.same_as_git(), (1, 1, 1));
        repo.commit();
        assert_eq!(repo.same_as_git(), (0, 0, 0));
    } else {
        eprintln!("not checked with a real link");
    }
}

#[test]
fn a_linked_worktree() {
    let repo = Repo::with(&[("a", "1\n"), ("Cargo.toml", "")]);
    let tree = repo.outside().join("tree");
    repo.git(&[
        "worktree",
        "add",
        "-q",
        tree.to_str().unwrap(),
        "-b",
        "other",
    ]);
    fs::write(tree.join("a"), "1\n2\n").unwrap();
    assert_eq!(repo.same_as_git_in(&tree), (1, 1, 0));
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    let project = repo.read_in(&tree);
    assert_eq!(project.branch.as_deref(), Some("other"));
    assert_eq!(project.root.as_deref(), Some(&*tree));
    // The main one may have no files of its own.
    repo.git(&["config", "core.bare", "true"]);
    assert_eq!(repo.same_as_git_in(&tree), (1, 1, 0));
    assert_eq!(repo.changes(), None);
    // And the settings of each one may be apart.
    repo.git(&["config", "core.bare", "false"]);
    repo.git(&["config", "extensions.worktreeConfig", "true"]);
    repo.git_in(&tree, &["config", "--worktree", "core.autocrlf", "true"]);
    fs::write(tree.join("a"), "1\r\n").unwrap();
    assert_eq!(repo.same_as_git_in(&tree), (0, 0, 0));
}

#[test]
fn a_merge_conflict() {
    let repo = Repo::with(&[
        ("a", "1\n2\n3\n"),
        ("b", "1\n"),
        ("gone", "1\n"),
        ("z", "1\n"),
    ]);
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("a", "1\ntheirs\n3\n");
    repo.write("gone", "1\n2\n");
    repo.write("both", "theirs\n");
    repo.write("new", "1\n");
    repo.commit();
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a", "1\nours\n3\n");
    repo.write("both", "ours\n");
    repo.remove("gone");
    repo.commit();
    assert!(
        !repo
            .try_git_in(repo.root(), &["merge", "-q", "other"])
            .status
            .success()
    );
    repo.write("z", "2\n");
    let (files, ..) = repo.same_as_git();
    assert!(files >= 4, "{files}");
    // Solved, but not staged yet.
    repo.write("a", "1\nours\n3\n");
    repo.same_as_git();
    repo.remove("both");
    repo.same_as_git();
    repo.remove("gone");
    repo.same_as_git();
}

#[test]
fn a_submodule() {
    let library = Repo::with(&[("lib.c", "1\n")]);
    let repo = Repo::with(&[("a", "1\n")]);
    let from = library.root().to_str().unwrap();
    repo.git(&["submodule", "--quiet", "add", from, "libs/x"]);
    assert_eq!(repo.same_as_git().0, 2);
    repo.commit();
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    let inside = repo.path("libs/x");
    fs::write(inside.join("untracked"), "").unwrap();
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    // On the same commit but with changes: one file, whose line git does not count.
    fs::write(inside.join("lib.c"), "2\n").unwrap();
    assert_eq!(repo.same_as_git(), (1, 0, 0));
    repo.git_in(&inside, &["add", "lib.c"]);
    assert_eq!(repo.same_as_git(), (1, 0, 0));
    for (ignore, files) in [("dirty", 0), ("untracked", 1), ("all", 0)] {
        repo.git(&["config", "submodule.libs/x.ignore", ignore]);
        assert_eq!(repo.same_as_git().0, files, "{ignore}");
    }
    repo.git_in(&inside, &["commit", "-q", "-m", "x"]);
    assert_eq!(repo.same_as_git().0, 0);
    repo.git(&["config", "--unset", "submodule.libs/x.ignore"]);
    assert_eq!(repo.same_as_git(), (1, 1, 1));
    repo.git(&["add", "libs/x"]);
    assert_eq!(repo.same_as_git(), (1, 1, 1));

    // From inside, it is a repository like any other.
    fs::write(inside.join("lib.c"), "2\n3\n").unwrap();
    assert_eq!(repo.same_as_git(), (1, 1, 1));
    assert_eq!(repo.same_as_git_in(&inside), (1, 1, 0));
    // Not downloaded, and then without its folder.
    repo.commit();
    repo.git(&["submodule", "--quiet", "deinit", "-f", "libs/x"]);
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    fs::remove_dir_all(&inside).unwrap();
    assert_eq!(repo.same_as_git(), (1, 0, 1));
}

#[test]
fn a_sparse_checkout() {
    let files = [
        ("a/x", "1\n"),
        ("b/x", "1\n"),
        ("b/c/y", "1\n"),
        ("top", "1\n"),
    ];
    let repo = Repo::with(&files);
    for sparse_index in ["--no-sparse-index", "--sparse-index"] {
        repo.git(&["sparse-checkout", "set", "--cone", sparse_index, "a"]);
        assert!(!repo.path("b").exists());
        assert_eq!(repo.same_as_git(), (0, 0, 0));
        repo.write("a/x", "2\n");
        assert_eq!(repo.same_as_git(), (1, 1, 1));
        repo.write("a/x", "1\n");
    }
}

#[test]
fn every_version_of_the_index() {
    let repo = Repo::with(&[
        ("a/b/c", "1\n"),
        ("a/b/d", "1\n"),
        ("a/e", "1\n"),
        ("f", "1\n"),
    ]);
    for version in ["2", "3", "4"] {
        repo.git(&["update-index", "--index-version", version]);
        assert_eq!(repo.same_as_git(), (0, 0, 0));
        repo.write("a/b/d", "2\n");
        assert_eq!(repo.same_as_git(), (1, 1, 1));
        repo.write("a/b/d", "1\n");
    }
    // Most of a split one is in another file.
    repo.git(&["update-index", "--split-index"]);
    repo.write("f", "2\n");
    repo.git(&["add", "f"]);
    assert_eq!(repo.changes(), None);
}

#[test]
fn what_is_not_supported_has_no_changes() {
    let repo = Repo::with(&[("a", "1\n")]);
    for (hash, references) in [("sha256", "files"), ("sha1", "reftable")] {
        let other = repo.outside().join(hash);
        let (hash, references) = (
            format!("--object-format={hash}"),
            format!("--ref-format={references}"),
        );
        repo.git(&["init", "-q", &hash, &references, other.to_str().unwrap()]);
        let project = repo.read_in(&other);
        assert_eq!(project.changes, None);
        assert_eq!(project.root.as_deref(), Some(&*other));
    }
}

#[test]
fn from_any_folder_of_the_repository() {
    let repo = Repo::with(&[
        ("Cargo.toml", ""),
        ("web/package.json", "{}\n"),
        ("web/src/x", ""),
    ]);
    repo.write("web/package.json", "{ }\n");
    let project = repo.read_in(&repo.path("web/src"));
    assert_eq!(project.root.as_deref(), Some(repo.root()));
    assert_eq!(project.language, Some(Language::JavaScript));
    assert_eq!(project.changes.map(|c| c.files), Some(1));
    assert_eq!(repo.read_in(repo.root()).language, Some(Language::Rust));
    let up = repo.path("web/src/../..");
    assert_eq!(repo.read_in(&up).root.as_deref(), Some(repo.root()));
    // Out of it there is nothing.
    assert_eq!(repo.read_in(repo.outside()), Project::default());
    assert_eq!(
        repo.read_in(&repo.path("missing/folder")),
        Project::default()
    );
}
