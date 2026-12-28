//! Reads the index of git: which files are tracked, and what each was like when it was recorded.
//!
//! It is read here and not with `gix-index` because a hostile index kills the process there: a
//! deeply nested `TREE` extension overflows the stack, and the shared prefixes of version 4 turn
//! 1 MiB into gigabytes (D102). This reader keeps the file and one path, and nothing else grows.

use std::time::UNIX_EPOCH;

use gix_hash::ObjectId;

use crate::error::{Error, Result};
use crate::files::read_dated;
use crate::mode;
use crate::repo::Repo;

/// Longest index that is read: some 600 000 files.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Longest path. Git for Windows takes no more.
pub(crate) const MAX_PATH: usize = 4096;
const HEADER: usize = 12;
const ID: usize = 20;
/// An entry before its path, without the second flags.
const FIXED: usize = 62;

/// Seconds and nanoseconds since 1970, as git saves them.
pub(crate) type Time = (u32, u32);

/// What `modified` is for git; a time that does not fit is never equal to a saved one.
pub(crate) fn time_of(meta: &std::fs::Metadata) -> Time {
    let since = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    since
        .and_then(|d| Some((u32::try_from(d.as_secs()).ok()?, d.subsec_nanos())))
        .unwrap_or((u32::MAX, u32::MAX))
}

pub(crate) struct Index {
    data: Vec<u8>,
    version: u32,
    count: u32,
    /// When it was written.
    written: Time,
}

/// A tracked file. Its path is in [`Entries::path`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) id: ObjectId,
    pub(crate) mode: u32,
    /// Not 0 in a merge conflict.
    pub(crate) stage: u8,
    /// The folder is not looked at: `skip-worktree` or `assume-unchanged`.
    pub(crate) unwatched: bool,
    modified: Time,
    /// The low half of the size of the file.
    size: u32,
}

impl Index {
    /// The index of `repo`, checked from end to end. Without one, nothing is tracked.
    pub(crate) fn open(repo: &Repo) -> Result<Self> {
        match read_dated(&repo.own.join("index"), MAX_BYTES)? {
            Some((data, meta)) => Self::new(data, time_of(&meta)),
            None => Ok(Self {
                data: Vec::new(),
                version: 2,
                count: 0,
                written: (0, 0),
            }),
        }
    }

    fn new(data: Vec<u8>, written: Time) -> Result<Self> {
        let header = data.get(..HEADER).ok_or(Error::Damaged)?;
        if !header.starts_with(b"DIRC") {
            return Err(Error::Damaged);
        }
        let (version, count) = (be32(&header[4..]), be32(&header[8..]));
        if !(2..=4).contains(&version) {
            return Err(Error::Unsupported);
        }
        let index = Self {
            data,
            version,
            count,
            written,
        };
        index.verify()?;
        Ok(index)
    }

    /// Goes through everything once, so that nothing is counted from half an index.
    fn verify(&self) -> Result<()> {
        let mut entries = self.entries();
        let mut before: Vec<u8> = Vec::new();
        let mut before_stage = 0;
        while let Some(entry) = entries.next()? {
            let path = entries.path();
            // In order, and never twice: both sides are read together, path by path.
            if (path, entry.stage) <= (&before[..], before_stage) {
                return Err(Error::Damaged);
            }
            before.clear();
            before.extend_from_slice(path);
            before_stage = entry.stage;
        }
        let mut rest = entries.data;
        while rest.len() > ID {
            let (head, after) = rest.split_at_checked(8).ok_or(Error::Damaged)?;
            // Git may skip an extension that starts in upper case. The others change what is
            // tracked: `sdir` is only a warning that there are folders among the entries, and
            // with `link` (`core.splitIndex`) most entries are in another file.
            if !head[0].is_ascii_uppercase() && !head.starts_with(b"sdir") {
                return Err(Error::Unsupported);
            }
            let size = usize::try_from(be32(&head[4..])).map_err(|_| Error::Damaged)?;
            rest = after.get(size..).ok_or(Error::Damaged)?;
        }
        if rest.len() == ID {
            Ok(())
        } else {
            Err(Error::Damaged)
        }
    }

    pub(crate) fn entries(&self) -> Entries<'_> {
        Entries {
            data: self.data.get(HEADER..).unwrap_or_default(),
            version: self.version,
            left: self.count,
            path: Vec::new(),
        }
    }

    /// Whether the file that `entry` recorded is still the one of `size` and `modified`, as far
    /// as can be told without opening it.
    ///
    /// Git compares seconds; the fractions tell apart two writes of the same second, but not
    /// every program saves them whole. The creation time is not compared: a copy of a folder has
    /// a new one in every file, and only git can write down that they are the same.
    pub(crate) fn is_as_recorded(&self, entry: &Entry, size: u64, modified: Time) -> bool {
        let (seconds, nanos) = entry.modified;
        let unit = [1_000_000_000, 1_000_000, 1_000]
            .into_iter()
            .find(|unit| nanos % unit == 0)
            .unwrap_or(1);
        let rounded = |t: Time| (t.0, t.1 / unit);
        // Written in the same instant as the index, or after: it may have changed again since.
        let racy = rounded(self.written) <= rounded(entry.modified);
        #[allow(clippy::cast_possible_truncation)] // Git saves the low half.
        let same_size = entry.size == size as u32;
        same_size && !racy && rounded(modified) == (seconds, nanos / unit)
    }
}

/// The entries in the order of git: by path, byte by byte.
pub(crate) struct Entries<'a> {
    data: &'a [u8],
    version: u32,
    left: u32,
    path: Vec<u8>,
}

impl Entries<'_> {
    /// The path of the last entry read, with `/`. Not checked: it may say anything.
    pub(crate) fn path(&self) -> &[u8] {
        &self.path
    }

    pub(crate) fn next(&mut self) -> Result<Option<Entry>> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        let start = self.data;
        let (fixed, mut rest) = start.split_at_checked(FIXED).ok_or(Error::Damaged)?;
        let id = ObjectId::from_bytes_or_panic(&fixed[40..60]);
        let flags = u16::from_be_bytes([fixed[60], fixed[61]]);
        let mut unwatched = flags & 0x8000 != 0;
        if flags & 0x4000 != 0 {
            let (more, after) = rest.split_at_checked(2).ok_or(Error::Damaged)?;
            if self.version == 2 {
                return Err(Error::Damaged);
            }
            unwatched |= more[0] & 0x40 != 0;
            rest = after;
        }
        if self.version == 4 {
            let (dropped, after) = varint(rest)?;
            let kept = self.path.len().checked_sub(dropped).ok_or(Error::Damaged)?;
            self.path.truncate(kept);
            rest = after;
        } else {
            self.path.clear();
        }
        let end = rest
            .iter()
            .take(MAX_PATH + 1)
            .position(|b| *b == 0)
            .ok_or(Error::Damaged)?;
        self.path.extend_from_slice(&rest[..end]);
        if self.path.is_empty() || self.path.len() > MAX_PATH {
            return Err(Error::Damaged);
        }
        let used = start.len() - rest.len() + end;
        let used = match self.version {
            4 => used + 1,
            // From 1 to 8 zeros, up to a multiple of 8.
            _ => (used + 8) & !7,
        };
        self.data = start.get(used..).ok_or(Error::Damaged)?;
        let mode = mode::known(be32(&fixed[24..])).ok_or(Error::Damaged)?;
        // Only the folders of a sparse index end so.
        if self.path.ends_with(b"/") != (mode == mode::TREE) {
            return Err(Error::Damaged);
        }
        Ok(Some(Entry {
            id,
            mode,
            stage: u8::try_from(flags >> 12 & 3).unwrap_or(0),
            unwatched,
            modified: (be32(&fixed[8..]), be32(&fixed[12..])),
            size: be32(&fixed[36..]),
        }))
    }
}

/// The first four bytes of `bytes`, which has them.
fn be32(bytes: &[u8]) -> u32 {
    bytes
        .first_chunk()
        .map_or(0, |four| u32::from_be_bytes(*four))
}

/// The number of version 4 that says how much of the path before is dropped.
fn varint(data: &[u8]) -> Result<(usize, &[u8])> {
    let mut value = 0_usize;
    for (i, byte) in data.iter().enumerate().take(4) {
        value = value << 7 | usize::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Ok((value, &data[i + 1..]));
        }
        value += 1;
    }
    Err(Error::Damaged)
}

#[cfg(test)]
mod tests;
