//! Changes that are easy to miss: what is on disk is not what the folder or the index say.

use std::fs;
use std::io::Write;
use std::time::Duration;

use dolf_project::{Changes, Lines};

use crate::repo::Repo;

const TEN: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";

#[test]
fn a_file_that_another_program_keeps_open() {
    let repo = Repo::with(&[("a", "1\n"), ("dir/b", "1\n")]);
    let mut open = fs::File::options()
        .append(true)
        .open(repo.path("dir/b"))
        .unwrap();
    open.write_all(b"2\n").unwrap();
    // The folder still says the size of before.
    assert_eq!(repo.same_as_git(), (1, 1, 0));
}

#[test]
fn a_file_edited_through_another_hard_link() {
    let repo = Repo::with(&[("a", "1\n"), ("dir/b", "1\n")]);
    let other = repo.outside().join("other");
    fs::hard_link(repo.path("dir/b"), &other).unwrap();
    fs::write(other, "1\n2\n").unwrap();
    assert_eq!(repo.same_as_git(), (1, 1, 0));
}

/// `b` is not on disk.
fn sparse(more: &[&str]) -> Repo {
    let repo = Repo::with(&[("a/x", TEN), ("b/x", TEN), ("b/c/y", TEN), ("z", TEN)]);
    let set = ["sparse-checkout", "set", "--cone"];
    repo.git(&[&set, more, &["a"]].concat());
    assert!(!repo.path("b").exists());
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    repo
}

#[test]
fn a_file_that_a_sparse_checkout_leaves_out_counts_if_it_is_there() {
    let repo = sparse(&[]);
    repo.write("b/x", "other\n");
    assert_eq!(repo.same_as_git(), (1, 1, 10));
    repo.write("b/x", TEN);
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    // Something else in its folder is not it.
    let repo = sparse(&[]);
    repo.write("b/new", "1\n");
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    // Unless git is told that it may be there.
    repo.git(&["config", "sparse.expectFilesOutsideOfPatterns", "true"]);
    repo.write("b/x", "other\n");
    assert_eq!(repo.same_as_git(), (0, 0, 0));
}

#[test]
fn a_folder_that_a_sparse_index_leaves_out_is_unknown_if_it_is_there() {
    let repo = sparse(&["--sparse-index"]);
    // Without anything that is tracked.
    repo.write("b/new", "1\n");
    repo.write("b/c/new", "1\n");
    assert_eq!(repo.changes(), Some(repo.git_changes(repo.root())));
    repo.write("b/c/y", "other\n");
    let unknown = Changes {
        files: 0,
        lines: None,
    };
    assert_eq!(repo.changes(), Some(unknown));
    assert_eq!(repo.git_changes(repo.root()).files, 1);

    // What the folder has is only asked for if it is there: it may not be in this computer.
    let repo = sparse(&["--sparse-index"]);
    let id = repo.git(&["rev-parse", "HEAD:b"]);
    let (start, end) = id.trim().split_at(2);
    fs::rename(
        repo.path(&format!(".git/objects/{start}/{end}")),
        repo.outside().join("gone"),
    )
    .unwrap();
    let none = Lines {
        added: 0,
        removed: 0,
    };
    let clean = Changes {
        files: 0,
        lines: Some(none),
    };
    assert_eq!(repo.changes(), Some(clean));
    // Not knowing it does not hide the others.
    repo.write("b/new", "1\n");
    repo.write("z", "other\n");
    let partial = Changes {
        files: 1,
        lines: None,
    };
    assert_eq!(repo.changes(), Some(partial));
}

#[test]
fn a_setting_in_a_file_that_is_not_read_may_change_the_ends_of_line() {
    let repo = Repo::with(&[("a", TEN), ("b", TEN), ("text", TEN)]);
    repo.write(".git/info/attributes", "text text\n");
    let include = "[core]\nautocrlf = false\n[include]\npath = more\n";
    repo.user_config(include);
    fs::write(
        repo.outside().join("home/more"),
        "[core]\nautocrlf = true\n",
    )
    .unwrap();
    // Where there is no CRLF, or the attributes decide, it does not matter.
    repo.write("a", format!("{TEN}11\n"));
    repo.write("text", format!("{TEN}11\n").replace('\n', "\r\n"));
    assert_eq!(repo.same_as_git(), (2, 2, 0));
    // This one changed, with one setting or the other. How many lines, it depends.
    repo.write("b", format!("{TEN}11\n").replace('\n', "\r\n"));
    let partial = |files| Some(Changes { files, lines: None });
    assert_eq!(repo.changes(), partial(3));
    // And here whether it changed at all.
    repo.write("b", TEN.replace('\n', "\r\n"));
    repo.touch("b", Duration::from_mins(1));
    assert_eq!(repo.changes(), partial(2));
    // A setting that comes later is the one that counts.
    repo.user_config(&format!("{include}[core]\nautocrlf = true\n"));
    assert_eq!(repo.same_as_git(), (2, 2, 0));
}

#[test]
fn a_setting_of_a_subsection_is_not_the_one_without_it() {
    let repo = Repo::with(&[("a", "1\n2\n")]);
    repo.user_config("[core \"x\"]\nautocrlf = true\n[diff \"x\"]\nrenames = false\n");
    repo.write("a", "1\r\n2\r\n");
    assert_eq!(repo.same_as_git(), (1, 2, 2));
    repo.git(&["checkout", "-q", "a"]);
    repo.git(&["mv", "a", "b"]);
    assert_eq!(repo.same_as_git(), (1, 0, 0));
}
