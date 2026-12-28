use std::fs;

use super::*;
use crate::config::Source;

/// The attributes of a folder, and a repository without objects.
struct Opened(Attributes, Objects);

impl Opened {
    fn of(&mut self, path: &[u8]) -> Result<Rules> {
        self.0.of(path, &mut self.1)
    }
}

fn open(dir: &Path, settings: &str) -> Opened {
    fs::create_dir_all(dir.join(".git/objects")).unwrap();
    let mut config = Config::default();
    config.add(settings.as_bytes(), Source::User).unwrap();
    let repo = Repo::open(dir).unwrap();
    let index = Index::open(&repo).unwrap();
    let mut objects = Objects::open(&repo.common).unwrap();
    let user = UserFiles::default();
    let attributes = Attributes::new(&repo, &config, &user, &index, &mut objects).unwrap();
    Opened(attributes, objects)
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
