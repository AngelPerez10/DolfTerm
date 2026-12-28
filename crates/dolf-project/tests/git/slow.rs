//! Repositories made so that reading them never ends.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use crate::repo::{Repo, index_of};

#[test]
fn a_tree_that_multiplies_itself_ends_in_time() {
    let repo = Repo::with(&[("a", "1\n")]);
    let blob = repo.git(&["rev-parse", "HEAD:a"]);
    let list = repo.outside().join("list");
    let tree_of = |mode: &str, kind: &str, id: &str, count: u32| {
        let lines: Vec<_> = (0..count)
            .map(|n| format!("{mode} {kind} {}\t{n}\n", id.trim()))
            .collect();
        fs::write(&list, lines.concat()).unwrap();
        let sh = format!(
            "git mktree < '{}'",
            list.to_str().unwrap().replace('\\', "/")
        );
        repo.git(&["-c", &format!("alias.x=!{sh}"), "x"])
    };
    let mut tree = tree_of("100644", "blob", &blob, 10);
    for _ in 0..12 {
        tree = tree_of("040000", "tree", &tree, 10);
    }
    let commit = repo.git(&["commit-tree", "-m", "x", tree.trim()]);
    repo.git(&["update-ref", "HEAD", commit.trim()]);
    let changes = repo.read_soon(repo.root()).changes.unwrap();
    assert!(changes.is_partial() && changes.files > 1_000);
    // And one deeper than any path.
    for _ in 0..30 {
        tree = tree_of("040000", "tree", &tree, 1);
    }
    let commit = repo.git(&["commit-tree", "-m", "x", tree.trim()]);
    repo.git(&["update-ref", "HEAD", commit.trim()]);
    repo.read_soon(repo.root());
}

#[test]
fn a_submodule_that_is_the_repository_itself_ends() {
    let repo = Repo::with(&[("a", "1\n")]);
    let id = repo.git(&["rev-parse", "HEAD"]);
    fs::create_dir(repo.path("x")).unwrap();
    fs::write(repo.path("x/.git"), "gitdir: ../.git\n").unwrap();
    let entry = format!("160000,{},x", id.trim());
    repo.git(&["update-index", "--add", "--cacheinfo", &entry]);
    let changes = repo.read_soon(repo.root()).changes.unwrap();
    assert_eq!(changes.files, 1);
}

#[test]
fn patterns_made_to_be_slow_end_in_time() {
    let name = "a".repeat(100);
    let repo = Repo::with(&[(&name, "1\n"), ("b", "1\n")]);
    let slow = format!("{}b text\n", "*a".repeat(40));
    repo.write(".gitattributes", slow.repeat(1024 * 1024 / slow.len()));
    repo.write(&name, "2\n");
    repo.write("b", "2\n");
    repo.read_soon(repo.root());
}

/// A repository where one line of attributes takes minutes, with `end` after its pattern.
fn with_doubles(end: &str) -> Repo {
    let path = format!("{}f", "a/".repeat(56));
    let repo = Repo::with(&[(&path, "1\n")]);
    let pattern = "**/a/".repeat(28);
    repo.write(".gitattributes", format!("{pattern}b text{end}\n"));
    repo.write(&path, "22\n");
    repo
}

#[test]
fn a_pattern_that_doubles_its_time_is_not_compared() {
    let repo = with_doubles("");
    // Whether the file is text is not known, so neither is what changed.
    let changes = repo.read_soon(repo.root()).changes.unwrap();
    assert!(changes.is_partial());
    repo.cancel_soon(repo.root(), Duration::from_millis(50));
}

#[test]
fn many_patterns_that_are_not_so_slow_end_in_time() {
    let repo = with_deep_file(500);
    // As slow as a pattern may be: each line takes about a millisecond.
    let pattern = format!("{}**/{}b", "**/d/".repeat(3), "d*/".repeat(27));
    repo.write(".gitattributes", format!("{pattern} text\n").repeat(4_000));
    let changes = repo.read_soon(repo.root()).changes.unwrap();
    assert!(changes.is_partial());
    repo.cancel_soon(repo.root(), Duration::from_millis(300));
}

#[test]
fn a_line_as_long_as_the_ones_that_git_ignores_is_ignored() {
    // Git does not read it, so whoever clones the repository sees nothing strange.
    let repo = with_doubles(&" ".repeat(2048));
    repo.read_soon(repo.root());
    assert_eq!(repo.same_as_git(), (1, 1, 1));
    // One byte is the difference, on disk and in the index.
    for (len, crlf_changes) in [(2047, false), (2048, true)] {
        let repo = Repo::with(&[("a", "1\n2\n")]);
        let rule = "a text";
        let rule = format!("{rule}{}\n", " ".repeat(len - rule.len()));
        repo.write(".gitattributes", rule);
        repo.write("a", "1\r\n2\r\n");
        repo.git(&["add", ".gitattributes"]);
        for on_disk in [true, false] {
            if !on_disk {
                repo.remove(".gitattributes");
            }
            let files = repo.same_as_git().0;
            assert_eq!(files, u32::from(crlf_changes) + u32::from(on_disk), "{len}");
        }
    }
}

/// A repository whose only file is below `depth` folders, and changed.
fn with_deep_file(depth: usize) -> Repo {
    let repo = Repo::with(&[("a", "1\n")]);
    let blob = repo.git(&["rev-parse", "HEAD:a"]);
    // The long form, since the path is longer than what Windows takes by default.
    let mut at = PathBuf::from(format!(r"\\?\{}", repo.root().display()));
    for _ in 0..depth {
        at.push("d");
        fs::create_dir(&at).unwrap();
    }
    fs::write(at.join("f"), "2\n").unwrap();
    let path = format!("{}f", "d/".repeat(depth));
    let index = index_of(&mut [(0o100_644, blob.trim(), path)]);
    fs::write(repo.path(".git/index"), index).unwrap();
    repo
}

#[test]
fn a_file_below_hundreds_of_folders_ends_in_time() {
    let repo = with_deep_file(800);
    let changes = repo.read_soon(repo.root()).changes.unwrap();
    assert!(changes.is_partial());
    repo.cancel_soon(repo.root(), Duration::from_millis(100));
}

#[test]
fn many_submodules_that_are_slow_to_open_end_in_time() {
    let repo = Repo::with(&[("a", "1\n")]);
    let head = repo.git(&["rev-parse", "HEAD"]);
    fs::create_dir_all(repo.path("shared/objects")).unwrap();
    repo.write("shared/HEAD", "ref: refs/heads/none\n");
    // All of it is read to know that the branch is not there.
    repo.write("shared/packed-refs", "x\n".repeat(16 * 1024 * 1024 - 1));
    let names = (0..200).map(|n| format!("s{n:03}"));
    let mut entries: Vec<_> = names.map(|n| (0o160_000, head.trim(), n)).collect();
    for (_, _, name) in &entries {
        repo.write(&format!("{name}/.git"), "gitdir: ../shared\n");
    }
    fs::write(repo.path(".git/index"), index_of(&mut entries)).unwrap();
    let changes = repo.read_soon(repo.root()).changes.unwrap();
    assert!(changes.is_partial());
    repo.cancel_soon(repo.root(), Duration::from_millis(100));
}
