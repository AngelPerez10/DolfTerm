//! Packs written by hand: what a chain gives, and where it is left.

use std::cell::Cell;
use std::sync::atomic::AtomicBool;

use gix_hash::{Kind as Hash, ObjectId};

use super::super::delta::tests::varint_of;
use super::*;
use crate::Limits;
use crate::budget::endless;
use crate::stored::zlib;

const MIB: u64 = 1024 * 1024;
const BLOB: u8 = 3;
const BY_OFFSET: u8 = 6;
const BY_ID: u8 = 7;
const START: &[u8] = b"PACK\0\0\0\x02\0\0\0\x01";

/// What an entry of a pack starts with.
fn header(kind: u8, len: usize) -> Vec<u8> {
    let low = kind << 4 | u8::try_from(len & 0xf).unwrap();
    match len >> 4 {
        0 => vec![low],
        rest => [vec![low | 0x80], varint_of(rest as u64)].concat(),
    }
}

/// A difference that says that it writes `len` bytes over `base`, with these steps.
fn delta(base: u64, len: u64, steps: &[u8]) -> Vec<u8> {
    [varint_of(base), varint_of(len), steps.to_vec()].concat()
}

/// The steps that copy the first `len` bytes of the base.
fn copy(len: u64) -> Vec<u8> {
    let mut steps = Vec::new();
    let mut from = 0;
    while from < len {
        let piece = (len - from).min(0xff_ffff);
        let (at, size) = (from.to_le_bytes(), piece.to_le_bytes());
        steps.push(0xff);
        steps.extend(at[..4].iter().chain(&size[..3]));
        from += piece;
    }
    steps
}

/// A pack with the file `whole` and `deltas`, each one over the one before; and where the last
/// one is.
fn pack(whole: &[u8], deltas: &[Vec<u8>]) -> (tempfile::TempDir, File, u64) {
    let mut bytes = START.to_vec();
    let mut last = bytes.len();
    bytes.extend(header(BLOB, whole.len()));
    bytes.extend(zlib(whole));
    for delta in deltas {
        let at = bytes.len();
        bytes.extend(header(BY_OFFSET, delta.len()));
        // The groups go from the highest one, and each one but the last counts one more.
        let mut distance = at - last;
        let mut groups = vec![u8::try_from(distance & 0x7f).unwrap()];
        while distance > 0x7f {
            distance = (distance >> 7) - 1;
            groups.insert(0, u8::try_from(distance & 0x7f).unwrap() | 0x80);
        }
        bytes.extend(groups);
        bytes.extend(zlib(delta));
        last = at;
    }
    let (dir, file) = open(bytes);
    (dir, file, last as u64)
}

fn open(mut bytes: Vec<u8>) -> (tempfile::TempDir, File) {
    bytes.extend([0; 20]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.pack");
    std::fs::write(&path, bytes).unwrap();
    let file = File::at(&path, Hash::Sha1).unwrap();
    (dir, file)
}

fn read_last(whole: &[u8], deltas: &[Vec<u8>], max: u64) -> Result<Vec<u8>> {
    let (_dir, file, last) = pack(whole, deltas);
    let entry = file.entry(last).unwrap();
    let mut inflate = Inflate::default();
    let (kind, object) = read(&file, entry, |_| None, max, &mut inflate, &endless())?;
    assert_eq!(kind, Kind::Blob);
    Ok(object)
}

/// What is found out from the lengths that a chain says, before any step.
fn refused(lengths: &[u64]) -> Error {
    let mut base = 0;
    let deltas: Vec<_> = lengths
        .iter()
        .map(|&len| delta(std::mem::replace(&mut base, len), len, &[]))
        .collect();
    read_last(b"", &deltas, 16 * MIB).unwrap_err()
}

#[test]
fn each_difference_goes_over_the_one_before() {
    assert_eq!(read_last(b"", &[], 0), Ok(Vec::new()));
    assert_eq!(read_last(b"abc", &[], 3), Ok(b"abc".to_vec()));
    let deltas = [
        delta(3, 5, &[0x90, 3, 2, b'd', b'e']),
        delta(5, 3, &[0x91, 2, 3]),
        delta(3, 4, &[1, b'x', 0x90, 3]),
    ];
    assert_eq!(read_last(b"abc", &deltas[..1], 9), Ok(b"abcde".to_vec()));
    assert_eq!(read_last(b"abc", &deltas, 9), Ok(b"xcde".to_vec()));
    // The second one is not over what it says.
    let wrong = [deltas[0].clone(), deltas[2].clone()];
    assert_eq!(read_last(b"abc", &wrong, 9), Err(Error::Damaged));
}

#[test]
fn an_object_has_at_most_the_length_asked_for() {
    assert_eq!(read_last(b"abc", &[], 2), Err(Error::TooLong));
    let longer = [delta(3, 6, &[0x90, 3, 0x90, 3])];
    assert_eq!(read_last(b"abc", &longer, 6), Ok(b"abcabc".to_vec()));
    assert_eq!(read_last(b"abc", &longer, 5), Err(Error::TooLong));
}

#[test]
fn what_git_leaves_is_read() {
    let block = [7; 0x1000];
    // The longest text, that a first difference makes, 50 times.
    let mut deltas = vec![delta(0x1000, 16 * MIB, &[0xa0, 0x10].repeat(0x1000))];
    deltas.resize(50, delta(16 * MIB, 16 * MIB, &copy(16 * MIB)));
    let object = read_last(&block, &deltas, 16 * MIB).unwrap();
    assert!(object.len() as u64 == 16 * MIB && object.iter().all(|b| *b == 7));
    // The longest chain.
    let same = vec![delta(3, 3, &[0x90, 3]); 256];
    assert_eq!(read_last(b"abc", &same, 3), Ok(b"abc".to_vec()));
}

#[test]
fn a_chain_is_as_long_as_its_objects_are_short() {
    assert_eq!(refused(&[1; 257]), Error::TooLong);
    assert_eq!(refused(&[16 * MIB; 65]), Error::TooLong);
    assert_eq!(refused(&[u64::MAX]), Error::TooLong);
    // The object is short, but not those that it comes from.
    let mut hidden = vec![30 * MIB; 100];
    hidden.push(150);
    assert_eq!(refused(&hidden), Error::TooLong);
    assert_eq!(refused(&[40 * MIB, 150]), Error::TooLong, "memory");
    // Nothing of it is too much, but it does not do what it says.
    assert_eq!(refused(&[16 * MIB; 64]), Error::Damaged);
}

#[test]
fn an_endless_chain_is_left_soon() {
    let itself = delta(1, 1, &[0x90, 1]);
    let mut bytes = [START, &header(BY_ID, itself.len()), &[7; 20]].concat();
    bytes.extend(zlib(&itself));
    let (_dir, file) = open(bytes);
    let entry = file.entry(12).unwrap();
    let asked = Cell::new(0);
    let base = |id: &oid| {
        assert_eq!(id, ObjectId::from([7; 20]));
        asked.set(asked.get() + 1);
        Some(entry.clone())
    };
    let mut inflate = Inflate::default();
    let found = read(&file, entry.clone(), base, 1, &mut inflate, &endless());
    assert_eq!(found, Err(Error::TooLong));
    assert_eq!(asked.get(), MAX_DELTAS);
    let missing = read(&file, entry.clone(), |_| None, 1, &mut inflate, &endless());
    assert_eq!(missing, Err(Error::Damaged));
}

#[test]
fn a_stream_that_says_little_is_not_followed() {
    let stream = |blocks: usize| {
        let mut bytes = [START, &header(BLOB, 3)].concat();
        let own = zlib(b"abc");
        bytes.extend(&own[..2]);
        bytes.extend([0, 0, 0, 0xff, 0xff].repeat(blocks));
        bytes.extend(&own[2..]);
        let (dir, file) = open(bytes);
        let entry = file.entry(12).unwrap();
        let read = read(
            &file,
            entry,
            |_| None,
            9,
            &mut Inflate::default(),
            &endless(),
        );
        drop(file);
        drop(dir);
        read.map(|(_, object)| object)
    };
    assert_eq!(stream(100), Ok(b"abc".to_vec()));
    assert_eq!(stream(1_000), Err(Error::Damaged));
}

#[test]
fn it_is_left_once_the_reading_ends() {
    let (_dir, file, last) = pack(b"abc", &[]);
    let stop = AtomicBool::new(true);
    let budget = Budget::new(&Limits::default(), &stop);
    let entry = file.entry(last).unwrap();
    let found = read(&file, entry, |_| None, 9, &mut Inflate::default(), &budget);
    assert_eq!(found, Err(Error::Cancelled));
}
