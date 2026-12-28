//! What happens to a file.

use std::time::Duration;

use dolf_project::Changes;

use crate::repo::Repo;

const TEN: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";

fn repo() -> Repo {
    Repo::with(&[
        ("a.txt", TEN),
        ("dir/b.txt", "b\n"),
        ("dir/sub/c.txt", "c\n"),
    ])
}

#[test]
fn nothing_changed() {
    let repo = repo();
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    repo.write("untracked.txt", "x\n");
    repo.write("dir/untracked/x.txt", "x\n");
    assert_eq!(repo.same_as_git(), (0, 0, 0));
}

#[test]
fn modified_staged_or_not() {
    let repo = repo();
    repo.write("a.txt", TEN.replace("5\n", "five\n5.5\n"));
    assert_eq!(repo.same_as_git(), (1, 2, 1));
    repo.git(&["add", "a.txt"]);
    assert_eq!(repo.same_as_git(), (1, 2, 1));
    // Staged once, and then changed again.
    repo.write("a.txt", TEN.replace("5\n", "").replace("7\n", "seven\n"));
    assert_eq!(repo.same_as_git(), (1, 1, 2));
    // Staged, and then back as it was.
    repo.write("a.txt", TEN);
    assert_eq!(repo.same_as_git(), (0, 0, 0));
}

#[test]
fn added_and_deleted() {
    let repo = repo();
    repo.write("new.txt", "1\n2\n3");
    repo.git(&["add", "new.txt"]);
    assert_eq!(repo.same_as_git(), (1, 3, 0));
    repo.remove("new.txt");
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    repo.remove("dir/b.txt");
    assert_eq!(repo.same_as_git(), (1, 0, 1));
    repo.git(&["rm", "-q", "a.txt"]);
    assert_eq!(repo.same_as_git(), (2, 0, 11));
    // Out of the index, but still there: for git it is not a tracked file any more.
    repo.git(&["rm", "-q", "--cached", "dir/sub/c.txt"]);
    assert_eq!(repo.same_as_git(), (3, 0, 12));
    std::fs::remove_dir_all(repo.path("dir")).unwrap();
    assert_eq!(repo.same_as_git(), (3, 0, 12));
}

#[test]
fn an_empty_file_counts_without_lines() {
    let repo = repo();
    repo.write("empty.txt", "");
    repo.git(&["add", "empty.txt"]);
    assert_eq!(repo.same_as_git(), (1, 0, 0));
}

#[test]
fn intent_to_add() {
    let repo = repo();
    repo.write("new.txt", "1\n2\n");
    repo.write("empty.txt", "");
    repo.git(&["add", "-N", "new.txt", "empty.txt"]);
    assert_eq!(repo.same_as_git(), (2, 2, 0));
    repo.remove("new.txt");
    assert_eq!(repo.same_as_git(), (1, 0, 0));
}

#[test]
fn binary_files_have_no_lines() {
    let repo = Repo::with(&[("bin", "a\0b\nc\n"), ("text", "a\n"), ("gone", "\0\n\n")]);
    repo.write("bin", "a\0b\nc\nd\n");
    repo.write("text", "a\0\n");
    repo.remove("gone");
    assert_eq!(repo.same_as_git(), (3, 0, 0));
    // The zero is past what git looks at.
    repo.write("text", format!("{}\0\n", "a\n".repeat(4000)));
    assert_eq!(repo.same_as_git().0, 3);
    // What the attributes say goes first.
    repo.write(".gitattributes", "bin diff\ntext -diff\ngone binary\n");
    assert_eq!(repo.same_as_git(), (3, 1, 0));
}

#[test]
fn only_the_mode() {
    let repo = repo();
    repo.git(&["update-index", "--chmod=+x", "a.txt"]);
    assert_eq!(repo.same_as_git(), (1, 0, 0));
    repo.write("a.txt", format!("{TEN}11\n"));
    assert_eq!(repo.same_as_git(), (1, 1, 0));
    repo.write("a.txt", TEN);
    repo.commit();
    repo.git(&["update-index", "--chmod=+x", "a.txt"]);
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    // A repository that comes from another system: here nothing is executable.
    repo.git(&["config", "core.fileMode", "true"]);
    assert_eq!(repo.same_as_git(), (1, 0, 0));
}

#[test]
fn without_a_newline_at_the_end() {
    let repo = Repo::with(&[("a", "1\n2"), ("b", "1\n2\n"), ("c", "1")]);
    repo.write("a", "1\n2\n");
    repo.write("b", "1\n2");
    repo.write("c", "1\n2");
    assert_eq!(repo.same_as_git(), (3, 4, 3));
}

#[test]
fn touched_without_changes() {
    let repo = repo();
    repo.touch("a.txt", Duration::from_hours(24));
    assert_eq!(repo.same_as_git(), (0, 0, 0));
}

/// The same size and another content, in the instant when the index is written: only what it
/// says can tell.
#[test]
fn changed_right_after_it_was_staged() {
    for _ in 0..10 {
        let repo = Repo::with(&[("a", "one\n")]);
        repo.write("a", "two\n");
        assert_eq!(repo.same_as_git(), (1, 1, 1));
    }
}

#[test]
fn a_file_is_now_a_folder_and_the_other_way_round() {
    let repo = repo();
    repo.remove("a.txt");
    repo.write("a.txt/inside", "x\n");
    std::fs::remove_dir_all(repo.path("dir/sub")).unwrap();
    repo.write("dir/sub", "file\n");
    assert_eq!(repo.same_as_git(), (2, 0, 11));
    repo.git(&["add", "-A"]);
    assert_eq!(repo.same_as_git().0, 4);
}

#[test]
fn names_in_the_order_of_git() {
    let names = [
        "a-b", "a.b", "a/b", "a0", "ab", "B", "ñ", "a b", "z/a", "z.a", "z-a", "z/a.b/c",
    ];
    let repo = Repo::new();
    for name in &names {
        repo.write(name, "1\n");
    }
    repo.commit();
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    for (n, name) in names.iter().enumerate() {
        repo.write(name, "2\n");
        let n = u32::try_from(n + 1).unwrap();
        assert_eq!(repo.same_as_git().0, n, "{name}");
    }
    assert_eq!(repo.changes().map(|c: Changes| c.is_partial()), Some(false));
}

#[test]
fn a_file_that_is_not_watched_is_as_the_index_says() {
    let repo = repo();
    repo.git(&["update-index", "--assume-unchanged", "a.txt"]);
    repo.git(&["update-index", "--skip-worktree", "dir/b.txt"]);
    repo.write("a.txt", "x\n");
    repo.remove("dir/b.txt");
    assert_eq!(repo.same_as_git(), (0, 0, 0));
}

/// Numbers in no special order, always the same ones.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(self.0 >> 33).unwrap() % end
    }
}

#[test]
fn many_edits_of_many_files() {
    let repo = Repo::new();
    let mut random = Random(7);
    let line = |random: &mut Random| match random.below(8) {
        0 => "\n".to_owned(),
        1 => "}\r\n".to_owned(),
        _ => format!("line {}\n", random.below(400)),
    };
    for round in 0..2 {
        for n in 0..60 {
            let path = format!("d{}/{n}", n % 7);
            let mut lines: Vec<String> = match round {
                0 => (0..random.below(500)).map(|_| line(&mut random)).collect(),
                _ => std::fs::read_to_string(repo.path(&path))
                    .unwrap()
                    .split_inclusive('\n')
                    .map(str::to_owned)
                    .collect(),
            };
            for _ in 0..round * random.below(20) {
                let at = random.below(lines.len() + 1);
                let end = (at + random.below(6)).min(lines.len());
                let new: Vec<_> = (0..random.below(6)).map(|_| line(&mut random)).collect();
                lines.splice(at..end, new);
            }
            if round == 1 && n % 5 == 0 {
                repo.remove(&path);
                repo.write(&format!("moved/{}", n % 4 + n), lines.concat());
            } else {
                repo.write(&path, lines.concat());
            }
        }
        if round == 0 {
            repo.commit();
        }
        repo.git(&["add", "-A"]);
    }
    let (files, added, removed) = repo.same_as_git();
    assert!(files > 40 && added > 500 && removed > 500);
}
