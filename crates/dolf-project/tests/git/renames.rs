//! Files with another name or in another folder.

use crate::repo::Repo;

/// `lines` lines that no other text has.
fn text(of: &str, lines: usize) -> String {
    (0..lines).map(|n| format!("{of} line {n}\n")).collect()
}

fn moved(repo: &Repo, from: &str, to: &str) {
    std::fs::create_dir_all(repo.path(to).parent().unwrap()).unwrap();
    std::fs::rename(repo.path(from), repo.path(to)).unwrap();
}

#[test]
fn the_same_content_is_one_file_without_lines() {
    let repo = Repo::with(&[("a.txt", &text("a", 20)), ("empty", ""), ("x/same", "s\n")]);
    repo.git(&["mv", "a.txt", "b.txt"]);
    assert_eq!(repo.same_as_git(), (1, 0, 0));
    repo.git(&["mv", "empty", "nothing"]);
    repo.git(&["mv", "x/same", "same"]);
    assert_eq!(repo.same_as_git(), (3, 0, 0));
    // Not tracked: git only sees that it went.
    moved(&repo, "b.txt", "c.txt");
    assert_eq!(repo.same_as_git(), (3, 0, 20));
}

#[test]
fn moved_and_edited() {
    let repo = Repo::with(&[("a.txt", &text("a", 20)), ("b.txt", &text("b", 20))]);
    moved(&repo, "a.txt", "dir/a.txt");
    moved(&repo, "b.txt", "other.txt");
    repo.write("dir/a.txt", format!("{}new\n", text("a", 18)));
    repo.write("other.txt", format!("{}{}", text("b", 12), text("c", 8)));
    repo.git(&["add", "-A"]);
    assert_eq!(repo.same_as_git(), (2, 9, 10));
    repo.git(&["config", "diff.renames", "false"]);
    assert_eq!(repo.same_as_git(), (4, 39, 40));
}

#[test]
fn too_different_is_another_file() {
    let repo = Repo::with(&[("a.txt", &text("a", 20))]);
    repo.remove("a.txt");
    repo.write("b.txt", format!("{}{}", text("a", 8), text("b", 12)));
    repo.git(&["add", "-A"]);
    assert_eq!(repo.same_as_git(), (2, 20, 20));
}

#[test]
fn the_best_of_many() {
    let repo = Repo::new();
    for n in 0..6 {
        let own = text(&format!("own {n}"), 10);
        repo.write(&format!("old/{n}.txt"), format!("{}{own}", text("all", 20)));
    }
    repo.commit();
    for n in 0..6 {
        let own = text(&format!("own {n}"), 10 - n);
        repo.remove(&format!("old/{n}.txt"));
        repo.write(&format!("new/x{n}"), format!("{}{own}", text("all", 20)));
    }
    repo.git(&["add", "-A"]);
    assert_eq!(repo.same_as_git(), (6, 0, 15));
}

#[test]
fn the_same_name_counts_when_many_are_alike() {
    let same = text("same", 10);
    let repo = Repo::with(&[("a/x", &same), ("a/y", &same), ("a/z", &same)]);
    for name in ["z", "y"] {
        repo.git(&["mv", &format!("a/{name}"), &format!("b{name}")]);
    }
    std::fs::create_dir(repo.path("c")).unwrap();
    repo.git(&["mv", "by", "c/y"]);
    assert_eq!(repo.same_as_git(), (2, 0, 0));
}

#[test]
fn renamed_with_other_ends_of_line_or_binary() {
    let old = text("a", 30);
    let repo = Repo::with(&[("a.txt", &old), ("b.bin", &format!("\0{old}"))]);
    moved(&repo, "a.txt", "c.txt");
    repo.write("c.txt", old.replace('\n', "\r\n"));
    moved(&repo, "b.bin", "d.bin");
    repo.write("d.bin", format!("\0{old}more\n"));
    repo.git(&["add", "-A"]);
    assert_eq!(repo.same_as_git(), (2, 30, 30));
}
