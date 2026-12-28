use super::*;

fn repository(text: &str) -> Config {
    let mut config = Config::default();
    config.add(text.as_bytes(), Source::Repository).unwrap();
    config
}

fn values(text: &str) -> Vec<(String, String, String, Option<String>)> {
    let mut found = Vec::new();
    parse(text.as_bytes(), &mut |s| {
        found.push((
            s.section.to_owned(),
            s.subsection.to_owned(),
            s.key.to_owned(),
            s.value.map(str::to_owned),
        ));
    })
    .unwrap();
    found
}

#[test]
fn reads_the_syntax_of_git() {
    let text = "\u{feff}# comment\r\n[Core] AutoCRLF = input ; why\r\n\tbare\n\
                [submodule \"a \\\"b\\\\\"]\n path = \"x # y\"  \n\
                [old.Style]\nk = one \\\n  two\n[e]\nv = \"a\\tb\" c  \n";
    let expected = [
        ("core", "", "autocrlf", Some("input")),
        ("core", "", "bare", None),
        ("submodule", "a \"b\\", "path", Some("x # y")),
        ("old", "style", "k", Some("one   two")),
        ("e", "", "v", Some("a\tb c")),
    ];
    let found = values(text);
    let found: Vec<_> = found
        .iter()
        .map(|(s, sub, k, v)| (s.as_str(), sub.as_str(), k.as_str(), v.as_deref()))
        .collect();
    assert_eq!(found, expected);
}

#[test]
fn what_git_refuses_is_damaged() {
    for text in [
        "key = 1",
        "[",
        "[a",
        "[a \"b",
        "[a \"b\\",
        "[a \"b\" c]",
        "[a]\n= 1",
        "[a]\nk v",
        "[a]\nk = \"open",
        "[a]\nk = \\x",
        "[a]\nk = \\",
        "[ñ]",
    ] {
        let read = parse(text.as_bytes(), &mut |_| {});
        assert_eq!(read, Err(Error::Damaged), "{text:?}");
    }
    assert_eq!(parse(&[b'[', 0xff], &mut |_| {}), Err(Error::Damaged));
}

#[test]
fn the_last_value_is_the_one_that_counts() {
    let mut config = Config::default();
    let user = b"[core]\nautocrlf = true\nattributesFile = ~/a\n[diff]\nrenames = no";
    config.add(user, Source::User).unwrap();
    assert!(config.crlf && !config.renames);
    assert_eq!(config.attributes.as_deref(), Some("~/a"));
    let own = b"[core]\nautocrlf = false\nfilemode = 0\nsymlinks = off\nignorecase";
    config.add(own, Source::Repository).unwrap();
    assert!(!config.crlf && !config.file_mode && !config.symlinks && config.ignore_case);
}

#[test]
fn a_repository_that_needs_more_is_not_supported() {
    for (text, unsupported) in [
        ("[core]\nrepositoryformatversion = 1", false),
        ("[core]\nrepositoryformatversion = 2", true),
        (
            "[extensions]\nobjectFormat = sha1\npartialClone = origin",
            false,
        ),
        ("[extensions]\nobjectFormat = sha256", true),
        ("[extensions]\nrefStorage = reftable", true),
        ("[extensions]\nsomethingNew", true),
    ] {
        assert_eq!(repository(text).unsupported, unsupported, "{text}");
    }
    // The user's own files do not say what a repository is.
    let mut config = Config::default();
    let text = b"[extensions]\nrefStorage = reftable\n[core]\nbare\nworktree = /x";
    config.add(text, Source::User).unwrap();
    assert!(config == Config::default());
}

#[test]
fn a_submodule_is_ignored_by_its_path() {
    let mut config = Config::default();
    let modules = b"[submodule \"x\"]\npath = libs/x\nignore = all\n[submodule \"y\"]\n\
                    path = libs/y\nignore = dirty\n[core]\nautocrlf = true";
    config.add(modules, Source::Modules).unwrap();
    assert_eq!(config.ignored("libs/x"), Ignore::All);
    assert_eq!(config.ignored("libs/z"), Ignore::Untracked);
    assert!(!config.crlf, "a committed file changes no setting");
    config
        .add(b"[submodule \"y\"]\nignore = none", Source::Repository)
        .unwrap();
    assert_eq!(config.ignored("libs/y"), Ignore::Untracked);
}
