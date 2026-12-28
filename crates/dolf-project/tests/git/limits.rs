//! A reading that does not go to the end.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use dolf_project::{Changes, Limits, Lines, read};

use crate::repo::{Repo, index_of};

const NO_HURRY: Duration = Duration::from_mins(1);

/// `count` files of one line, all of them changed.
fn many(count: u32) -> Repo {
    let repo = Repo::new();
    for n in 0..count {
        repo.write(&format!("d{}/{n}", n % 10), "1\n");
    }
    repo.commit();
    for n in 0..count {
        repo.write(&format!("d{}/{n}", n % 10), "2\n");
    }
    repo
}

fn partial(files: u32) -> Changes {
    Changes { files, lines: None }
}

#[test]
fn past_the_files_only_their_number() {
    let repo = many(30);
    let changes = |files| {
        let limits = Limits {
            files,
            time: NO_HURRY,
            ..Limits::default()
        };
        repo.read_with(repo.root(), &limits).changes
    };
    assert_eq!(changes(30), Some(repo.git_changes(repo.root())));
    assert_eq!(changes(29), Some(partial(30)));
    assert_eq!(changes(0), Some(partial(30)));
}

#[test]
fn past_the_bytes_only_the_number_of_files() {
    let repo = many(10);
    // Of each file, what it was and what it is.
    let changes = |bytes| {
        let limits = Limits {
            bytes,
            time: NO_HURRY,
            ..Limits::default()
        };
        repo.read_with(repo.root(), &limits).changes
    };
    assert_eq!(changes(40), Some(repo.git_changes(repo.root())));
    assert_eq!(changes(39), Some(partial(10)));
    assert_eq!(changes(0), Some(partial(10)));
}

#[test]
fn a_long_binary_file_costs_nothing() {
    let repo = Repo::with(&[("image", "\0"), ("a", "1\n")]);
    let mut image = vec![1; 20 * 1024 * 1024];
    image[100] = 0;
    repo.write("image", image);
    repo.write("a", "2\n");
    assert_eq!(repo.same_as_git(), (2, 1, 1));
    // A text of that size is not compared.
    repo.write("a", "x\n".repeat(9 * 1024 * 1024));
    assert_eq!(repo.changes(), Some(partial(2)));
}

#[test]
fn what_a_submodule_takes_comes_back() {
    let repo = Repo::with(&[("a", "1\n")]);
    let lib = Repo::with(&[("lib", "1\n")]);
    // An index of 8 MiB. Together they are more than what a reading may have.
    let mut index = std::fs::read(lib.path(".git/index")).unwrap();
    index.truncate(index.len() - 20);
    let more: u32 = 8 * 1024 * 1024;
    index.extend(b"MORE");
    index.extend(more.to_be_bytes());
    index.resize(index.len() + more as usize + 20, 0);
    std::fs::write(lib.path(".git/index"), index).unwrap();
    let head = lib.git(&["rev-parse", "HEAD"]);
    let blob = repo.git(&["rev-parse", "HEAD:a"]);
    let mut entries = vec![(0o100_644, blob.trim(), "a".to_owned())];
    for n in 0..20 {
        let pointer = format!("gitdir: {}\n", lib.path(".git").display());
        repo.write(&format!("s{n:02}/.git"), pointer);
        repo.write(&format!("s{n:02}/lib"), "1\n");
        entries.push((0o160_000, head.trim(), format!("s{n:02}")));
    }
    std::fs::write(repo.path(".git/index"), index_of(&mut entries)).unwrap();
    let limits = Limits {
        time: NO_HURRY,
        ..Limits::default()
    };
    // Each one is new, and has no changes of its own.
    let lines = Some(Lines {
        added: 20,
        removed: 0,
    });
    let changes = repo.read_with(repo.root(), &limits).changes;
    assert_eq!(changes, Some(Changes { files: 20, lines }));
}

#[test]
fn without_time_there_is_still_a_branch() {
    let repo = many(5);
    repo.write("Cargo.toml", "");
    let limits = Limits {
        time: Duration::ZERO,
        ..Limits::default()
    };
    let project = repo.read_with(repo.root(), &limits);
    assert_eq!(project.branch.as_deref(), Some("main"));
    assert!(project.language.is_some());
    assert_eq!(project.changes, Some(partial(0)));
}

#[test]
fn cancelled_before_or_in_the_middle() {
    let repo = many(300);
    let user = repo.user();
    let limits = Limits {
        time: NO_HURRY,
        ..Limits::default()
    };
    let stop = AtomicBool::new(true);
    assert_eq!(read(repo.root(), &user, &limits, &stop), None);
    for wait in [1, 3, 10] {
        repo.cancel_soon(repo.root(), Duration::from_millis(wait));
    }
}
