//! What it takes to build an object of a pack out of its chain of differences, found out before
//! building it: nothing of what `gix-pack` does can be cancelled, not even counting them.

use gix_hash::oid;
use gix_pack::data;
use gix_pack::data::entry::Header;
use gix_zlib::Inflate;

use crate::error::{Error, Result};

/// Differences that make up one object: git leaves 50, or 250 if asked.
const MAX_DELTAS: u32 = 256;
/// Bytes that those differences may write, all of them: each one writes a whole object, which is
/// not the last one and may be much longer.
const MAX_WORK: u64 = 1024 * 1024 * 1024;
/// What a difference starts with, at most: the lengths of its base and of what it writes.
const LENGTHS: usize = 20;
/// Compressed bytes that hold those lengths. A stream may go on forever without giving any.
const MAX_START: usize = 4096;

type File = data::File<gix_pack::MMap>;

/// The length of the object at `entry`, if building it does not take too long. `base` finds the
/// one that a difference names by its id.
pub(super) fn length(
    data: &File,
    mut entry: data::Entry,
    base: impl Fn(&oid) -> Option<data::Entry>,
    inflate: &mut Inflate,
) -> Result<u64> {
    let mut length = None;
    let mut work = 0_u64;
    for _ in 0..=MAX_DELTAS {
        let next = match entry.header {
            Header::OfsDelta { base_distance } => entry
                .checked_base_pack_offset(base_distance)
                .and_then(|at| data.entry(at).ok()),
            Header::RefDelta { base_id } => base(&base_id),
            Header::Commit | Header::Tree | Header::Blob | Header::Tag => {
                return Ok(length.unwrap_or(entry.decompressed_size));
            }
        };
        let written = written_by(data, &entry, inflate)?;
        length.get_or_insert(written);
        work = work.saturating_add(written);
        if work > MAX_WORK {
            return Err(Error::TooLong);
        }
        entry = next.ok_or(Error::Damaged)?;
    }
    Err(Error::TooLong)
}

/// The length of what the difference at `entry` writes, as it says.
fn written_by(data: &File, entry: &data::Entry, inflate: &mut Inflate) -> Result<u64> {
    let all = data.entry_slice(entry.data_offset..data.pack_end() as u64);
    let all = all.ok_or(Error::Damaged)?;
    let mut lengths = [0; LENGTHS];
    inflate.reset();
    let (_, _, len) = inflate
        .prefix(&all[..all.len().min(MAX_START)], &mut lengths)
        .map_err(|_| Error::Damaged)?;
    let mut lengths = lengths[..len].iter();
    varint(&mut lengths)?;
    varint(&mut lengths)
}

/// A number in groups of 7 bits, the lowest first.
fn varint<'a>(bytes: &mut impl Iterator<Item = &'a u8>) -> Result<u64> {
    let mut number = 0;
    for shift in (0..u64::BITS).step_by(7) {
        let byte = bytes.next().ok_or(Error::Damaged)?;
        number |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(number);
        }
    }
    Err(Error::Damaged)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gix_hash::{Kind as Hash, ObjectId};

    use super::*;

    const MIB: u64 = 1024 * 1024;
    const BLOB: u8 = 3;
    const BY_OFFSET: u8 = 6;
    const BY_ID: u8 = 7;

    /// `content`, without compressing it (of at most 64 KiB).
    fn zlib(content: &[u8]) -> Vec<u8> {
        let len = u16::try_from(content.len()).unwrap();
        let (mut a, mut b) = (1_u32, 0_u32);
        for byte in content {
            a = (a + u32::from(*byte)) % 65521;
            b = (b + a) % 65521;
        }
        let mut out = vec![0x78, 0x01, 0x01];
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend(content);
        out.extend((b << 16 | a).to_be_bytes());
        out
    }

    fn number(mut n: u64) -> Vec<u8> {
        let mut out = Vec::new();
        while n > 0x7f {
            out.push(u8::try_from(n & 0x7f).unwrap() | 0x80);
            n >>= 7;
        }
        out.push(u8::try_from(n).unwrap());
        out
    }

    /// A pack with an empty file and, over it, differences that say that they write `lengths`,
    /// the first one over the file. Also, where the last one is.
    fn pack(lengths: &[u64]) -> (tempfile::TempDir, File, u64) {
        let mut bytes = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
        let mut last = bytes.len();
        bytes.push(BLOB << 4);
        bytes.extend(zlib(b""));
        let mut base = 0;
        for length in lengths {
            let delta = [number(base), number(*length)].concat();
            base = *length;
            let at = bytes.len();
            let distance = u8::try_from(at - last).unwrap();
            assert!(delta.len() < 16 && distance < 0x80);
            bytes.push(BY_OFFSET << 4 | u8::try_from(delta.len()).unwrap());
            bytes.push(distance);
            bytes.extend(zlib(&delta));
            last = at;
        }
        bytes.extend([0; 20]);
        let (dir, file) = open(&bytes);
        (dir, file, last as u64)
    }

    fn open(bytes: &[u8]) -> (tempfile::TempDir, File) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.pack");
        std::fs::write(&path, bytes).unwrap();
        let file = File::at(&path, Hash::Sha1).unwrap();
        (dir, file)
    }

    fn length_of(lengths: &[u64]) -> Result<u64> {
        let (_dir, file, last) = pack(lengths);
        let entry = file.entry(last).unwrap();
        length(&file, entry, |_| None, &mut Inflate::default())
    }

    #[test]
    fn the_length_is_the_one_of_the_last_difference() {
        assert_eq!(length_of(&[]), Ok(0));
        assert_eq!(length_of(&[300]), Ok(300));
        assert_eq!(length_of(&[300, 5, 70_000]), Ok(70_000));
        // What git leaves, of the longest text, and what it leaves if asked for more.
        assert_eq!(length_of(&[16 * MIB; 50]), Ok(16 * MIB));
        assert_eq!(length_of(&[4 * MIB; 250]), Ok(4 * MIB));
    }

    #[test]
    fn a_chain_is_as_long_as_its_objects_are_short() {
        assert_eq!(length_of(&[1; 256]), Ok(1));
        assert_eq!(length_of(&[1; 257]), Err(Error::TooLong));
        assert_eq!(length_of(&[4 * MIB; 256]), Ok(4 * MIB));
        assert_eq!(length_of(&[16 * MIB; 65]), Err(Error::TooLong));
        assert_eq!(length_of(&[u64::MAX]), Err(Error::TooLong));
        // The object is short, but not those that it comes from.
        let mut hidden = vec![30 * MIB; 100];
        hidden.push(150);
        assert_eq!(length_of(&hidden), Err(Error::TooLong));
    }

    #[test]
    fn an_endless_chain_is_left_soon() {
        let mut bytes = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
        let delta = [number(1), number(1)].concat();
        bytes.push(BY_ID << 4 | u8::try_from(delta.len()).unwrap());
        bytes.extend([7; 20]);
        bytes.extend(zlib(&delta));
        bytes.extend([0; 20]);
        let (_dir, file) = open(&bytes);
        let entry = file.entry(12).unwrap();
        let asked = Cell::new(0);
        let itself = |id: &oid| {
            assert_eq!(id, ObjectId::from([7; 20]));
            asked.set(asked.get() + 1);
            Some(entry.clone())
        };
        let found = length(&file, entry.clone(), itself, &mut Inflate::default());
        assert_eq!(found, Err(Error::TooLong));
        assert_eq!(asked.get(), MAX_DELTAS + 1);
        let missing = length(&file, entry.clone(), |_| None, &mut Inflate::default());
        assert_eq!(missing, Err(Error::Damaged));
    }

    #[test]
    fn a_difference_that_never_says_its_length_is_damaged() {
        let mut bytes = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
        bytes.push(BLOB << 4);
        bytes.extend(zlib(b""));
        let at = bytes.len();
        bytes.extend([BY_OFFSET << 4 | 2, u8::try_from(at - 12).unwrap()]);
        // Empty blocks, and the lengths at the end.
        bytes.extend([0x78, 0x01]);
        bytes.extend([0, 0, 0, 0xff, 0xff].repeat(MAX_START));
        bytes.extend(&zlib(&[1, 1])[2..]);
        bytes.extend([0; 20]);
        let (_dir, file) = open(&bytes);
        let entry = file.entry(at as u64).unwrap();
        let found = length(&file, entry, |_| None, &mut Inflate::default());
        assert_eq!(found, Err(Error::Damaged));
    }

    #[test]
    fn a_number_that_does_not_end_is_damaged() {
        assert_eq!(varint(&mut [0x80_u8; 20].iter()), Err(Error::Damaged));
        assert_eq!(varint(&mut [0x80_u8].iter()), Err(Error::Damaged));
        assert_eq!(varint(&mut number(u64::MAX).iter()), Ok(u64::MAX));
        assert_eq!(varint(&mut [0x91, 0x2e].iter()), Ok(5905));
    }
}
