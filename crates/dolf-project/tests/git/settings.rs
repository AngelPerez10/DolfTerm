//! Ends of line, attributes and filters.

use std::time::Duration;

use dolf_project::Lines;

use crate::repo::Repo;

const CRLF: &str = "1\r\n2\r\n3\r\n";

/// Adds a line at the end of a file.
fn append(repo: &Repo, path: &str, line: &str) {
    let mut text = std::fs::read(repo.path(path)).unwrap();
    text.extend_from_slice(line.as_bytes());
    repo.write(path, text);
}

#[test]
fn crlf_with_autocrlf() {
    for value in ["true", "input"] {
        let repo = Repo::new();
        repo.user_config(&format!("[core]\nautocrlf = {value}\n"));
        repo.write("a.txt", CRLF);
        repo.write("mixed.txt", "1\r\n2\n");
        repo.write("lone.txt", "1\r2\r\n");
        repo.write("bin", "1\r\n\0\r\n");
        repo.commit();
        assert_eq!(repo.same_as_git(), (0, 0, 0));
        for path in ["a.txt", "mixed.txt", "lone.txt", "bin"] {
            append(&repo, path, "4\r\n");
        }
        assert_eq!(repo.same_as_git(), (4, 3, 0));
        repo.write("a.txt", CRLF.replace("\r\n", "\n"));
        assert_eq!(repo.same_as_git().0, 3);
    }
}

#[test]
fn a_file_stored_with_crlf_stays_so() {
    let repo = Repo::with(&[("a.txt", CRLF)]);
    repo.user_config("[core]\nautocrlf = true\n");
    append(&repo, "a.txt", "4\r\n");
    assert_eq!(repo.same_as_git(), (1, 1, 0));
    // Unless the attributes say that it is text.
    repo.write(".gitattributes", "*.txt text\n");
    assert_eq!(repo.same_as_git(), (1, 4, 3));
}

#[test]
fn crlf_with_attributes() {
    let rules = "* text=auto\n*.keep -text\n*.lf text eol=lf\n*.crlf eol=crlf\n*.old crlf\n\
                 /dir/a.keep text\n*.none !text\n";
    let names = [
        "a.txt",
        "a.keep",
        "a.lf",
        "a.crlf",
        "a.old",
        "dir/a.keep",
        "a.none",
        "sub/a",
    ];
    let repo = Repo::with(&[(".gitattributes", rules)]);
    for name in names {
        repo.write(name, CRLF);
    }
    repo.git(&["add", "-A"]);
    assert_eq!(repo.same_as_git().0, 8);
    repo.commit();
    for name in names {
        append(&repo, name, "4\r\n");
    }
    assert_eq!(repo.same_as_git(), (8, 8, 0));
    // The nearest file wins, and it does not have to be committed.
    repo.write("sub/.gitattributes", "a -text\n");
    assert_eq!(repo.same_as_git(), (8, 11, 3));
    // Over all of them, the one of the repository.
    repo.write(".git/info/attributes", "* -text\n");
    assert_eq!(repo.same_as_git().0, 8);
}

#[test]
fn attributes_of_the_user_and_macros() {
    let repo = Repo::with(&[("a.dat", "1\n"), ("b.txt", CRLF), ("c.txt", "1\n")]);
    for name in ["a.dat", "b.txt", "c.txt"] {
        append(&repo, name, "2\n");
    }
    let attributes = repo.outside().join("home/mine");
    std::fs::write(&attributes, "[attr]data -diff\n*.dat data\nb.txt text\n").unwrap();
    repo.user_config("[core]\nattributesFile = ~/mine\n");
    assert_eq!(repo.same_as_git(), (3, 5, 3));
    repo.write(".gitattributes", "c.txt data\n");
    assert_eq!(repo.same_as_git(), (3, 4, 3));
    // Without a setting, the usual place.
    repo.user_config("");
    let usual = repo.outside().join("home/.config/git");
    std::fs::create_dir_all(&usual).unwrap();
    std::fs::rename(&attributes, usual.join("attributes")).unwrap();
    assert_eq!(repo.same_as_git(), (3, 4, 3));
}

#[test]
fn attributes_that_are_only_in_the_index() {
    let repo = Repo::with(&[
        (".gitattributes", "a.txt text\n"),
        ("dir/.gitattributes", "* text\n"),
    ]);
    repo.write("a.txt", CRLF);
    repo.write("dir/b", CRLF);
    repo.commit();
    repo.remove(".gitattributes");
    repo.remove("dir/.gitattributes");
    append(&repo, "a.txt", "4\r\n");
    append(&repo, "dir/b", "4\r\n");
    assert_eq!(repo.same_as_git(), (4, 2, 2));
}

/// One where `*.x` goes through the filter `name`.
fn with_filter(name: &str) -> Repo {
    let repo = Repo::with(&[("a.x", "1\n"), ("b.txt", "1\n")]);
    repo.write(".gitattributes", format!("*.x filter={name}\n"));
    repo.commit();
    repo
}

#[test]
fn a_filter_without_a_program_does_nothing() {
    let repo = with_filter("nobody");
    append(&repo, "a.x", "2\n");
    assert_eq!(repo.same_as_git(), (1, 1, 0));
}

#[test]
fn what_only_a_filter_knows_is_never_made_up() {
    let repo = with_filter("known");
    repo.git(&["config", "filter.known.clean", "cat"]);
    append(&repo, "b.txt", "2\n");
    assert_eq!(
        repo.same_as_git(),
        (1, 1, 0),
        "the other file does not matter"
    );
    append(&repo, "a.x", "2\n");
    let changes = repo.changes().unwrap();
    assert!(changes.is_partial());
    assert_eq!(changes.files, 1, "only the one that surely changed");
    // Staged, git already knows what it is.
    repo.git(&["add", "a.x"]);
    repo.touch("a.x", Duration::from_mins(1));
    // It says that the other one is not as in the index.
    repo.try_git_in(repo.root(), &["update-index", "--refresh"]);
    assert_eq!(repo.same_as_git(), (2, 2, 0));
}

fn pointer(byte: char, size: u32) -> String {
    let id = byte.to_string().repeat(64);
    format!("version https://git-lfs.github.com/spec/v1\noid sha256:{id}\nsize {size}\n")
}

#[test]
fn git_lfs_is_known_by_the_size() {
    let repo = Repo::with(&[
        ("big.bin", &pointer('a', 5_000)),
        ("more.bin", &pointer('b', 9)),
    ]);
    repo.write(
        ".gitattributes",
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    );
    repo.commit();
    // The pointers as they are: nothing was downloaded.
    repo.git(&["config", "filter.lfs.clean", "exit 1 #"]);
    repo.touch("big.bin", Duration::from_mins(1));
    assert_eq!(repo.changes().unwrap().lines, Some(Lines::default()));
    // The content of the pointer, of the same size: it may be the same or not.
    repo.write("big.bin", "x".repeat(5_000));
    let changes = repo.changes().unwrap();
    assert!(changes.is_partial() && changes.files == 0);
    // Another size, another pointer: as git would say, two lines of it.
    repo.write("big.bin", "x".repeat(5_001));
    let ours = repo.changes().unwrap();
    repo.git(&["config", "filter.lfs.clean", "cat home-made"]);
    repo.write("home-made", pointer('c', 5_001));
    assert_eq!(ours, repo.git_changes(repo.root()));
    assert_eq!((ours.files, ours.lines.unwrap().added), (1, 2));
}

/// Two answers that are not those of git, on purpose (D103).
#[test]
fn where_git_says_something_else() {
    let repo = Repo::with(&[("a.txt", "1\n2\n3\n")]);
    repo.git(&["config", "core.autocrlf", "true"]);
    repo.write("a.txt", format!("{CRLF}4\r\n"));
    repo.touch("a.txt", Duration::from_mins(1));
    repo.git(&["add", "a.txt"]);
    assert_eq!(repo.same_as_git(), (1, 1, 0));
    // The file is as it was staged, but git compares the one on disk without converting it.
    repo.git(&["config", "core.autocrlf", "false"]);
    let lines = |added, removed| Some(Lines { added, removed });
    assert_eq!(repo.changes().unwrap().lines, lines(1, 0));
    assert_eq!(repo.git_changes(repo.root()).lines, lines(4, 3));

    // A copy of a file that is still there is a new one, with all of its lines.
    let text: String = (0..20).map(|n| format!("line {n}\n")).collect();
    let repo = Repo::with(&[("a", &text)]);
    repo.git(&["config", "diff.renames", "copies"]);
    repo.write("a", format!("{text}more\n"));
    repo.write("b", &text);
    repo.git(&["add", "-A"]);
    let (ours, theirs) = (repo.changes().unwrap(), repo.git_changes(repo.root()));
    assert_eq!((ours.files, ours.lines), (2, lines(21, 0)));
    assert_eq!((theirs.files, theirs.lines), (2, lines(1, 0)));
}

#[test]
fn another_algorithm() {
    // As short as it can be, against the shortcuts that git takes by default.
    let old: String = (0..600).map(|n| format!("{}\n", n * n % 101)).collect();
    let new: String = (0..600).map(|n| format!("{}\n", n * 7 % 97)).collect();
    let repo = Repo::with(&[("a", &old)]);
    repo.write("a", new);
    let by_default = repo.same_as_git();
    repo.user_config("[diff]\nalgorithm = minimal\n");
    assert_ne!(repo.same_as_git(), by_default);
    // This one is not always the same as the one of git (D103).
    repo.user_config("[diff]\nalgorithm = histogram\n");
    repo.write("a", old.replace("4\n", "four\n"));
    repo.same_as_git();
}

/// Notepad used to write `.gitconfig` in the code page of the computer.
#[test]
fn settings_with_a_name_that_is_not_utf_8() {
    let name = b"[user]\nname = \xc1ngel\n";
    let repo = Repo::new();
    let config = b"email = test@example.com\n[core]\nautocrlf = true\n";
    std::fs::write(
        repo.outside().join("home/.gitconfig"),
        [&name[..], config].concat(),
    )
    .unwrap();
    repo.write("a.txt", CRLF);
    repo.commit();
    append(&repo, "a.txt", "4\r\n");
    assert_eq!(repo.same_as_git(), (1, 1, 0));
    // The same in the ones of the repository.
    let own = repo.path(".git/config");
    let config = std::fs::read(&own).unwrap();
    std::fs::write(&own, [&config[..], name].concat()).unwrap();
    assert_eq!(repo.same_as_git(), (1, 1, 0));
}

#[test]
fn settings_of_the_user_that_are_not_understood_make_nothing_up() {
    let repo = Repo::new();
    repo.user_config("[core]\nautocrlf = true\n");
    repo.write("a.txt", CRLF);
    repo.commit();
    repo.touch("a.txt", Duration::from_mins(1));
    assert_eq!(repo.same_as_git(), (0, 0, 0));
    // Git says where the error is and does nothing.
    repo.user_config("[core\nautocrlf = true\n");
    repo.touch("a.txt", Duration::from_mins(2));
    let changes = repo.changes().unwrap();
    assert!(changes.is_partial(), "{changes:?}");
    assert_eq!(changes.files, 0);
}

/// Git for Windows takes a byte that is not UTF-8 for the character with that number.
#[test]
fn paths_and_names_that_are_not_utf_8() {
    let repo = Repo::with(&[("a.txt", CRLF)]);
    append(&repo, "a.txt", "4\r\n");
    let folder = repo.outside().join("\u{c1}ngel");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("attrs"), "*.txt text\n").unwrap();
    let outside = repo.outside().to_str().unwrap().replace('\\', "/");
    let mut setting = format!("[core]\nattributesfile = {outside}/").into_bytes();
    setting.extend(b"\xc1ngel/attrs\n");
    let own = repo.path(".git/config");
    let config = std::fs::read(&own).unwrap();
    std::fs::write(&own, [&config[..], &setting].concat()).unwrap();
    assert_eq!(repo.same_as_git(), (1, 4, 3));
    // The name of a filter, with a program that is never run.
    let filter = b"[filter \"\xe1\"]\nclean = tr -d 2\n";
    std::fs::write(&own, [&config[..], filter].concat()).unwrap();
    repo.write(".git/info/attributes", b"*.txt filter=\xe1\n");
    let changes = repo.changes().unwrap();
    assert!(changes.is_partial(), "{changes:?}");
}

/// Whoever keeps `.gitconfig` in a repository of their own has a link at home. Making one needs a
/// permission that Windows does not give by default: without it, nothing is checked.
#[test]
fn settings_of_the_user_through_a_link() {
    let repo = Repo::new();
    repo.user_config("[core]\nautocrlf = true\n");
    repo.write("a.txt", CRLF);
    repo.commit();
    append(&repo, "a.txt", "4\r\n");
    let config = repo.outside().join("home/.gitconfig");
    let moved = repo.outside().join("moved");
    std::fs::rename(&config, &moved).unwrap();
    if std::os::windows::fs::symlink_file(&moved, &config).is_err() {
        eprintln!("not checked: this user cannot make links");
        return;
    }
    assert_eq!(repo.same_as_git(), (1, 1, 0));
}
