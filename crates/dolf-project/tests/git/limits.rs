//! A reading that does not go to the end.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use dolf_project::{Changes, Limits, read};

use crate::repo::Repo;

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
        stop.store(false, Ordering::Relaxed);
        std::thread::scope(|scope| {
            let reading = scope.spawn(|| read(repo.root(), &user, &limits, &stop));
            std::thread::sleep(Duration::from_millis(wait));
            stop.store(true, Ordering::Relaxed);
            let since = Instant::now();
            // It may have finished before.
            let _ = reading.join().unwrap();
            assert!(since.elapsed() < Duration::from_secs(5));
        });
    }
}
