//! Repositories made to harm whoever opens them.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dolf_project::Lines;

use crate::repo::Repo;

/// Everything under `folder`: when it was written, and its content. Of a folder only that it is
/// there: Windows brings its time up to date later.
fn everything(folder: &Path) -> BTreeMap<PathBuf, (SystemTime, Vec<u8>)> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let (entry, path) = entry.map(|e| (e.metadata().unwrap(), e.path())).unwrap();
            let what = if entry.is_dir() {
                folders.push(path.clone());
                (SystemTime::UNIX_EPOCH, Vec::new())
            } else {
                (entry.modified().unwrap(), fs::read(&path).unwrap())
            };
            found.insert(path, what);
        }
    }
    found
}

#[test]
fn no_program_of_the_settings_is_ever_run() {
    let repo = Repo::with(&[("a.txt", "1\n"), ("b.txt", "1\n")]);
    repo.write(".gitattributes", "a.txt filter=trap diff=trap merge=trap\n");
    repo.commit();
    let marks = repo.outside().join("marks");
    fs::create_dir(&marks).unwrap();
    let marks_for_sh = marks.to_str().unwrap().replace('\\', "/");
    for (n, key) in [
        "core.fsmonitor",
        "core.sshCommand",
        "core.editor",
        "core.pager",
        "core.askPass",
        "credential.helper",
        "diff.external",
        "diff.trap.command",
        "diff.trap.textconv",
        "filter.trap.clean",
        "filter.trap.smudge",
        "filter.trap.process",
        "merge.trap.driver",
        "gpg.program",
    ]
    .iter()
    .enumerate()
    {
        repo.git(&[
            "config",
            key,
            &format!("touch {marks_for_sh}/{n}; cat; false"),
        ]);
    }
    for hook in ["post-index-change", "pre-commit", "post-checkout"] {
        let text = format!("#!/bin/sh\ntouch {marks_for_sh}/{hook}\n");
        repo.write(&format!(".git/hooks/{hook}"), text);
    }
    for path in ["a.txt", "b.txt"] {
        repo.write(path, "1\n2\n");
    }
    let changes = repo.changes().unwrap();
    assert!(changes.is_partial());
    assert_eq!(changes.files, 1);
    assert_eq!(
        fs::read_dir(&marks).unwrap().count(),
        0,
        "something was run"
    );
    // The trap does work.
    repo.try_git_in(repo.root(), &["diff", "HEAD"]);
    assert_ne!(fs::read_dir(&marks).unwrap().count(), 0);
}

#[test]
fn nothing_is_written() {
    let repo = Repo::with(&[("a", "1\n"), ("dir/b", "1\n"), ("Cargo.toml", "")]);
    repo.git(&["repack", "-q", "-a", "-d"]);
    repo.write("a", "2\n");
    repo.git(&["add", "a"]);
    // Git would write down that it is still the same.
    repo.touch("dir/b", Duration::from_mins(1));
    let before = everything(repo.root());
    assert_eq!(repo.changes().unwrap().files, 1);
    for (path, now) in everything(repo.root()) {
        assert!(before.get(&path) == Some(&now), "{}", path.display());
    }
}

#[test]
fn a_path_of_the_index_never_leaves_the_folder() {
    let names = [
        "../secret",
        r"..\secret",
        "./secret",
        "C:/secret",
        r"C:\secrets",
        "C:secrets",
        "//secrets",
        r"\\secrets",
        "NUL.txt.x",
        "secret:xy",
        ".git/HEAD",
        "\u{f1}secret:",
    ];
    let long = "xx-secret";
    for name in names {
        let repo = Repo::with(&[(&long[..name.len().min(9)], "1\n")]);
        fs::write(repo.outside().join("secret"), "other\n").unwrap();
        let path = repo.path(".git/index");
        let mut index = fs::read(&path).unwrap();
        let from = &long.as_bytes()[..name.len().min(9)];
        let at = index.windows(from.len()).position(|w| w == from).unwrap();
        index[at..at + from.len()].copy_from_slice(&name.as_bytes()[..from.len()]);
        fs::write(path, index).unwrap();
        let changes = repo.changes().unwrap();
        // The one of the commit went, and of the other nothing is known.
        assert!(
            changes.is_partial() && changes.files == 1,
            "{name}: {changes:?}"
        );
    }
}

/// Every file of a repository, cut and with other bytes, one at a time.
#[test]
fn nothing_damaged_makes_it_panic() {
    let repo = Repo::with(&[
        ("a", "1\n"),
        ("dir/b", "1\n"),
        (".gitattributes", "* text=auto\n"),
    ]);
    let text: String = (0..200).map(|n| format!("line {n}\n")).collect();
    for n in 0..5 {
        repo.write("dir/b", format!("{text}{n}\n"));
        repo.commit();
    }
    repo.git(&["repack", "-q", "-a", "-d", "-f"]);
    repo.write("a", "2\n");
    repo.commit();
    repo.git(&["pack-refs", "--all"]);
    repo.write("a", "3\r\n");
    repo.write("dir/b", "x\n");
    let whole = repo.same_as_git();
    let files = everything(repo.root());
    let mut random = 1_u64;
    let mut next = |end: usize| {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(random >> 33).unwrap() % end.max(1)
    };
    for (path, (_, content)) in &files {
        let skipped = ["hooks", "logs", "description"];
        let is_skipped = |c: std::path::Component<'_>| skipped.iter().any(|s| c.as_os_str() == *s);
        if path.is_dir() || content.is_empty() || path.components().any(is_skipped) {
            continue;
        }
        // Git leaves the objects as read-only.
        let mut permissions = fs::metadata(path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions).unwrap();
        for round in 0..40 {
            let mut broken = content.clone();
            match round % 4 {
                0 => broken.truncate(next(content.len())),
                1 => broken[next(content.len())] ^= 1 << next(8),
                2 => {
                    let at = next(content.len());
                    let end = (at + 4).min(content.len());
                    broken[at..end].fill(if next(2) == 0 { 0xff } else { 0 });
                }
                _ => broken
                    .iter_mut()
                    .for_each(|b| *b = next(256).try_into().unwrap()),
            }
            fs::write(path, broken).unwrap();
            repo.read_soon(repo.root());
        }
        fs::write(path, content).unwrap();
    }
    let lines = Some(Lines {
        added: whole.1,
        removed: whole.2,
    });
    assert_eq!(repo.changes().unwrap().lines, lines);
}

#[test]
fn nothing_of_the_project_is_in_what_is_logged() {
    let repo = Repo::with(&[("a", "1\n")]);
    repo.git(&["checkout", "-q", "-b", "secret-branch"]);
    let project = repo.read_in(repo.root());
    assert_eq!(project.branch.as_deref(), Some("secret-branch"));
    let said = format!("{project:?}");
    assert!(!said.contains("secret") && !said.contains("repo"), "{said}");
}
