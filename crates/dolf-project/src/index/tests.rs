use super::*;
use crate::budget::endless;

const WRITTEN: Time = (2_000, 0);

/// One entry of 10 bytes written at 1 000.5 s.
fn entry(version: u32, path: &[u8], dropped: u8, stage: u16) -> Vec<u8> {
    let mut e = vec![0; 8];
    e.extend(1_000_u32.to_be_bytes());
    e.extend(500_000_000_u32.to_be_bytes());
    e.extend([0; 8]);
    e.extend(mode::FILE.to_be_bytes());
    e.extend([0; 8]);
    e.extend(10_u32.to_be_bytes());
    e.extend([7; ID]);
    e.extend((stage << 12 | 0xfff.min(u16::try_from(path.len()).unwrap())).to_be_bytes());
    if version == 4 {
        e.push(dropped);
        e.extend(path);
        e.push(0);
    } else {
        e.extend(path);
        e.resize((e.len() + 8) & !7, 0);
    }
    e
}

fn file(version: u32, entries: &[Vec<u8>], extensions: &[u8]) -> Vec<u8> {
    let mut data = b"DIRC".to_vec();
    data.extend(version.to_be_bytes());
    data.extend(u32::try_from(entries.len()).unwrap().to_be_bytes());
    data.extend(entries.concat());
    data.extend(extensions);
    data.extend([0; ID]);
    data
}

fn paths(data: Vec<u8>) -> Result<Vec<String>> {
    let index = Index::new(data, WRITTEN, &endless())?;
    let mut entries = index.entries();
    let mut found = Vec::new();
    while entries.next()?.is_some() {
        found.push(String::from_utf8_lossy(entries.path()).into_owned());
    }
    Ok(found)
}

fn extension(name: [u8; 4], size: u32) -> Vec<u8> {
    let mut e = name.to_vec();
    e.extend(size.to_be_bytes());
    e.resize(8 + usize::try_from(size).unwrap(), 1);
    e
}

#[test]
fn reads_the_paths_of_every_version() {
    for version in [2, 3] {
        let entries = [entry(version, b"a/b", 0, 0), entry(version, b"a/cd", 0, 0)];
        assert_eq!(
            paths(file(version, &entries, &[])).unwrap(),
            ["a/b", "a/cd"]
        );
    }
    let entries = [
        entry(4, b"a/b", 0, 0),
        entry(4, b"cd", 1, 0),
        entry(4, b"z", 4, 0),
    ];
    assert_eq!(paths(file(4, &entries, &[])).unwrap(), ["a/b", "a/cd", "z"]);
    assert_eq!(paths(file(2, &[], &[])).unwrap(), [""; 0]);
}

#[test]
fn what_is_out_of_order_or_repeated_is_damaged() {
    let e = |p: &[u8], stage| entry(2, p, 0, stage);
    for entries in [
        vec![e(b"b", 0), e(b"a", 0)],
        vec![e(b"a", 0), e(b"a", 0)],
        vec![e(b"a", 2), e(b"a", 1)],
        vec![e(b"", 0)],
    ] {
        assert_eq!(paths(file(2, &entries, &[])), Err(Error::Damaged));
    }
    let conflict = [e(b"a", 1), e(b"a", 2), e(b"a", 3)];
    assert_eq!(paths(file(2, &conflict, &[])).unwrap(), ["a"; 3]);
}

#[test]
fn an_extension_that_changes_what_is_tracked_is_not_supported() {
    let with = |e: Vec<u8>| paths(file(2, &[entry(2, b"a", 0, 0)], &e));
    assert!(with(extension(*b"TREE", 30)).is_ok());
    assert!(with([extension(*b"FSMN", 3), extension(*b"sdir", 0)].concat()).is_ok());
    assert_eq!(with(extension(*b"link", 20)), Err(Error::Unsupported));
    assert_eq!(with(extension(*b"next", 0)), Err(Error::Unsupported));
    let mut long = extension(*b"TREE", 4);
    long[4..8].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(with(long), Err(Error::Damaged));
}

#[test]
fn a_hostile_index_neither_nests_nor_multiplies() {
    // What overflows the stack of `gix-index`.
    let mut tree = b"a\x00-1 1\n".repeat(200_000);
    let mut nested = b"TREE".to_vec();
    nested.extend(u32::try_from(tree.len()).unwrap().to_be_bytes());
    nested.append(&mut tree);
    assert!(paths(file(2, &[entry(2, b"a", 0, 0)], &nested)).is_ok());

    // What makes it ask for gigabytes: every path repeats a long one, and adds a letter.
    let mut entries = vec![entry(4, &vec![b'a'; MAX_PATH - 1], 0, 0)];
    entries.push(entry(4, b"b", 0, 0));
    assert_eq!(paths(file(4, &entries, &[])).unwrap().len(), 2);
    entries.push(entry(4, b"b", 0, 0));
    assert_eq!(paths(file(4, &entries, &[])), Err(Error::Damaged));
}

#[test]
fn no_cut_and_no_flipped_bit_makes_it_panic() {
    for version in 2..=4 {
        let entries = [entry(version, b"a/b", 0, 0), entry(version, b"b", 3, 1)];
        let whole = file(version, &entries, &extension(*b"TREE", 9));
        let all = paths(whole.clone()).unwrap();
        for at in 0..whole.len() {
            // It is never taken for a shorter one: at most, an extension is missing.
            if let Ok(cut) = paths(whole[..at].to_vec()) {
                assert_eq!(cut, all, "cut at {at}");
            }
            for bit in 0..8 {
                let mut flipped = whole.clone();
                flipped[at] ^= 1 << bit;
                let _ = paths(flipped);
            }
        }
    }
}

#[test]
fn only_a_file_older_than_the_index_is_trusted() {
    let index = |written| {
        let data = file(2, &[entry(2, b"a", 0, 0)], &[]);
        let index = Index::new(data, written, &endless()).unwrap();
        let entry = index.entries().next().unwrap().unwrap();
        (index, entry)
    };
    let saved = (1_000, 500_000_000);
    let (later, mut entry) = index(WRITTEN);
    assert!(later.is_as_recorded(&entry, 10, saved));
    assert!(later.is_as_recorded(&entry, (1 << 32) + 10, saved));
    assert!(!later.is_as_recorded(&entry, 11, saved));
    assert!(!later.is_as_recorded(&entry, 10, (1_001, 500_000_000)));
    assert!(!later.is_as_recorded(&entry, 10, (1_000, 501_000_000)));
    // Half a second is all that was saved: a program that rounds to milliseconds.
    assert!(later.is_as_recorded(&entry, 10, (1_000, 500_000_100)));
    entry.modified.1 = 500_000_100;
    assert!(!later.is_as_recorded(&entry, 10, (1_000, 500_000_200)));
    // Only seconds were saved.
    entry.modified.1 = 0;
    assert!(later.is_as_recorded(&entry, 10, saved));

    let (same, entry) = index(saved);
    assert!(!same.is_as_recorded(&entry, 10, saved));
    let (same_ms, entry) = index((1_000, 500_000_900));
    assert!(!same_ms.is_as_recorded(&entry, 10, saved));
    let (next, entry) = index((1_000, 501_000_000));
    assert!(next.is_as_recorded(&entry, 10, saved));
}

#[test]
fn an_index_takes_its_length_out_of_the_memory() {
    let dir = tempfile::tempdir().unwrap();
    let git = dir.path().join(".git");
    std::fs::create_dir(&git).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let data = file(2, &[entry(2, b"a", 0, 0)], &[]);
    std::fs::write(git.join("index"), &data).unwrap();
    let budget = endless();
    let repo = Repo::open(dir.path(), &budget).unwrap();
    let whole = budget.memory_left();
    assert!(Index::open(&repo, &budget).is_ok());
    assert_eq!(budget.memory_left(), whole - data.len());
    budget.hold(budget.memory_left() - data.len() + 1).unwrap();
    assert_eq!(Index::open(&repo, &budget).err(), Some(Error::TooLong));
}
