use std::fs;

use super::*;
use crate::budget::endless;
use crate::config::Source;
use crate::content::Eol;

/// The attributes of a folder, and a repository without objects.
struct Opened<'a>(Attributes, Objects, Budget<'a>);

impl Opened<'_> {
    fn of(&mut self, path: &[u8]) -> Result<Rules> {
        self.0.of(path, &mut self.1, &self.2)
    }
}

fn open(dir: &Path, settings: &str) -> Opened<'static> {
    open_with(dir, settings, endless())
}

fn open_with<'a>(dir: &Path, settings: &str, budget: Budget<'a>) -> Opened<'a> {
    fs::create_dir_all(dir.join(".git/objects")).unwrap();
    let mut config = Config::default();
    config.add(settings.as_bytes(), Source::User).unwrap();
    let repo = Repo::open(dir, &budget).unwrap();
    let index = Index::open(&repo, &budget).unwrap();
    let mut objects = Objects::open(&repo.common, &budget).unwrap();
    let user = UserFiles::default();
    let attributes = Attributes::new(&repo, &config, &user, &index, &mut objects, &budget).unwrap();
    Opened(attributes, objects, budget)
}

#[test]
fn the_nearest_folder_wins_and_its_rules_end_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let write = |file: &str, text: &str| {
        let file = dir.path().join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write(".gitattributes", "* text\n/a/deep/x -text\n");
    write(
        "a/.gitattributes",
        "*.bin binary\nx eol=lf\n[attr]mine -text\ny mine\n",
    );
    write("b/.gitattributes", "* -text\n");
    let mut attributes = open(dir.path(), "");
    for (path, eol, text) in [
        ("x", Eol::Text, None),
        ("a/z.bin", Eol::Keep, Some(false)),
        ("a/deep/x", Eol::Keep, None),
        // Only the first folder defines macros.
        ("a/y", Eol::Text, None),
        ("b/x", Eol::Keep, None),
        ("b/missing/x", Eol::Keep, None),
        ("c/z.bin", Eol::Text, None),
        ("a/z.bin", Eol::Keep, Some(false)),
        ("z", Eol::Text, None),
    ] {
        let rules = attributes.of(path.as_bytes()).unwrap();
        assert_eq!((rules.eol, rules.text), (eol, text), "{path}");
    }
}

#[test]
fn a_filter_matters_if_it_has_a_program() {
    let dir = tempfile::tempdir().unwrap();
    let rules = "a filter=lfs\nb filter=mine\nc filter=none\nd working-tree-encoding=UTF-16\n\
                 e -filter\nf working-tree-encoding=UTF-8 ident\n";
    fs::write(dir.path().join(".gitattributes"), rules).unwrap();
    let programs = "[filter \"lfs\"]\nprocess = x\n[filter \"mine\"]\nclean = x\n\
                    [filter \"none\"]\nsmudge = x\nclean =\n";
    let of = |settings: &str, path: &str| {
        let rules = open(dir.path(), settings).of(path.as_bytes()).unwrap();
        (rules.filter, rules.ident)
    };
    for (path, filter) in [
        ("a", Filter::Lfs),
        ("b", Filter::Other),
        ("c", Filter::None),
        ("d", Filter::Other),
        ("e", Filter::None),
    ] {
        assert_eq!(of(programs, path), (filter, false), "{path}");
    }
    assert_eq!(of(programs, "f"), (Filter::None, true));
    assert_eq!(of("", "a").0, Filter::None);
    // The program may be in the other file.
    assert_eq!(of("[include]\npath = other", "c").0, Filter::Other);
}

#[test]
fn a_folder_that_cannot_be_read_fails_every_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a/.gitattributes");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let long = usize::try_from(MAX_ATTRIBUTES).unwrap() + 1;
    fs::write(path, "#".repeat(long)).unwrap();
    let mut attributes = open(dir.path(), "");
    for _ in 0..2 {
        assert_eq!(attributes.of(b"a/x"), Err(Error::TooLong));
        assert_eq!(attributes.of(b"a/b/x"), Err(Error::TooLong));
        assert!(attributes.of(b"b/x").is_ok());
        assert!(attributes.of(b"x").is_ok());
        assert_eq!(attributes.of(b"a/../x"), Err(Error::TooLong));
        assert_eq!(attributes.of(b"../x"), Err(Error::Unsupported));
    }
}

#[test]
fn what_the_folders_above_have_counts_too() {
    let dir = tempfile::tempdir().unwrap();
    let deep = "a/b/c/d/e/f/g/h";
    fs::create_dir_all(dir.path().join(deep)).unwrap();
    let part = usize::try_from(MAX_ATTRIBUTES).unwrap() / 5;
    for (at, _) in deep.match_indices('/') {
        let file = dir.path().join(&deep[..at]).join(".gitattributes");
        fs::write(file, "#".repeat(part)).unwrap();
    }
    let mut attributes = open(dir.path(), "");
    assert!(attributes.of(b"a/b/c/d/e/x").is_ok());
    assert_eq!(attributes.of(b"a/b/c/d/e/f/x"), Err(Error::TooLong));
    assert!(attributes.of(b"a/x").is_ok());
}

#[test]
fn the_memory_is_the_same_for_the_whole_reading() {
    let dir = tempfile::tempdir().unwrap();
    let half = usize::try_from(MAX_ATTRIBUTES).unwrap() / 2 - 100;
    for folder in ["a", "b", "c"] {
        fs::create_dir(dir.path().join(folder)).unwrap();
        let file = dir.path().join(folder).join(".gitattributes");
        fs::write(file, "#".repeat(half)).unwrap();
    }
    let mut attributes = open(dir.path(), "");
    // They are never open at the same time, but their names would stay.
    for _ in 0..2 {
        assert!(attributes.of(b"a/x").is_ok());
        assert!(attributes.of(b"b/x").is_ok());
        assert_eq!(attributes.of(b"c/x"), Err(Error::TooLong));
    }
    // The ones of a submodule are open with those of the repository.
    let mut inside = open_with(dir.path(), "", attributes.2);
    assert_eq!(inside.of(b"a/x"), Err(Error::TooLong));
    assert!(inside.of(b"x").is_ok());
}

#[test]
fn a_pattern_that_may_be_slow_is_only_unknown_where_it_counts() {
    let dir = tempfile::tempdir().unwrap();
    let slow = format!("{}b text\n", "**/a/".repeat(30));
    let write = |file: &str, text: &str| fs::write(dir.path().join(file), text).unwrap();
    fs::create_dir_all(dir.path().join("a/b")).unwrap();
    write("a/.gitattributes", &slow);
    write(".gitattributes", "* text\n");
    let mut attributes = open(dir.path(), "");
    assert_eq!(attributes.of(b"a/x"), Err(Error::TooLong));
    assert_eq!(attributes.of(b"a/b/x"), Err(Error::TooLong));
    assert_eq!(attributes.of(b"x").unwrap().eol, Eol::Text);
    // Nor is a path as long as those that make it slow.
    let long = format!("b/{}", "a/".repeat(patterns::MAX_PATH / 2));
    assert_eq!(attributes.of(long.as_bytes()), Err(Error::TooLong));
    // At the root it counts for every file, but the reading goes on.
    write(".gitattributes", &slow);
    assert_eq!(open(dir.path(), "").of(b"x"), Err(Error::TooLong));
    write(".gitattributes", "");
    fs::create_dir_all(dir.path().join(".git/info")).unwrap();
    write(".git/info/attributes", &slow);
    assert_eq!(open(dir.path(), "").of(b"x"), Err(Error::TooLong));
}

#[test]
fn every_part_of_a_file_counts_and_the_last_wins() {
    let dir = tempfile::tempdir().unwrap();
    let mine: Vec<_> = (0..300).map(|n| format!("*.a{n} mine\n")).collect();
    let last = "*.a299 text\n*.a298 !text eol=lf\n";
    let text = format!("[attr]mine -text\n{}{last}", mine.concat());
    fs::write(dir.path().join(".gitattributes"), text).unwrap();
    let mut attributes = open(dir.path(), "");
    assert!(attributes.0.folders.len() > 5);
    let mut eol = |path: &str| attributes.of(path.as_bytes()).unwrap().eol;
    assert_eq!(eol("d/x.a0"), Eol::Keep);
    assert_eq!(eol("d/x.a299"), Eol::Text);
    assert_eq!(eol("d/x.a298"), Eol::Text);
    assert_eq!(eol("d/x.a300"), Eol::Keep);
}
