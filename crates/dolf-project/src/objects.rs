//! Reads the objects of a repository: loose, packed and borrowed from another one.
//!
//! `gix-odb` is not used because it opens by itself whatever `objects/info/alternates` says,
//! `\\server\share` too (S29).

use std::path::{Path, PathBuf};

use gix_hash::{ObjectId, oid};
use gix_object::Kind;
use gix_zlib::{Inflate, Status};

use crate::budget::Budget;
use crate::error::{Error, Result};
use crate::files::{folder, read};
use crate::repo::local_folder;

mod pack;

/// Longest object that is not a file: a folder or a commit.
pub(crate) const MAX_TREE: u64 = 16 * 1024 * 1024;
/// Longest list of the repositories that this one borrows from.
const MAX_ALTERNATES: u64 = 64 * 1024;
/// Folders of objects, with the borrowed ones.
const MAX_PLACES: usize = 16;
/// `blob 18446744073709551615\0`, and some more.
const MAX_LOOSE_HEADER: usize = 64;

pub(crate) struct Objects {
    places: Vec<PathBuf>,
    packs: pack::Packs,
    inflate: Inflate,
}

impl Objects {
    pub(crate) fn open(common: &Path, budget: &Budget<'_>) -> Result<Self> {
        let mut places = vec![local_folder(&common.join("objects"), common)?];
        let mut next = 0;
        while let Some(place) = places.get(next).cloned() {
            budget.check()?;
            next += 1;
            for borrowed in alternates(&place, budget)? {
                if !places.contains(&borrowed) {
                    places.push(borrowed);
                }
                if places.len() > MAX_PLACES {
                    return Err(Error::TooLong);
                }
            }
        }
        Ok(Self {
            packs: pack::Packs::list(&places, budget)?,
            places,
            inflate: Inflate::default(),
        })
    }

    /// The content of the object `id`, of at most `max` bytes. One that is not here is an error:
    /// a partial clone would get it from the network.
    pub(crate) fn read(
        &mut self,
        id: &oid,
        kind: Kind,
        max: u64,
        budget: &Budget<'_>,
    ) -> Result<Vec<u8>> {
        // Git knows these two even where nobody wrote them.
        if id == ObjectId::empty_blob(id.kind()) || id == ObjectId::empty_tree(id.kind()) {
            return Ok(Vec::new());
        }
        let found = match self.packs.read(id, max, &mut self.inflate, budget)? {
            Some(found) => found,
            None => self.loose(id, max)?.ok_or(Error::Missing)?,
        };
        if found.0 == kind {
            Ok(found.1)
        } else {
            Err(Error::Damaged)
        }
    }

    fn loose(&mut self, id: &oid, max: u64) -> Result<Option<(Kind, Vec<u8>)>> {
        let hex = id.to_hex().to_string();
        let (start, name) = hex.split_at(2);
        for place in &self.places {
            let Some(place) = folder(place.join(start))? else {
                continue;
            };
            let max_packed = usize::try_from(max).map_or(usize::MAX, most_packed) as u64;
            if let Some(packed) = read(&place.join(name), max_packed)? {
                return inflate(&mut self.inflate, &packed, max).map(Some);
            }
        }
        Ok(None)
    }
}

/// Most bytes that `len` may take once compressed: a little more, if they do not compress.
fn most_packed(len: usize) -> usize {
    len.saturating_add(len / 8 + 4096)
}

/// The folders of objects that the one at `place` borrows from.
fn alternates(place: &Path, budget: &Budget<'_>) -> Result<Vec<PathBuf>> {
    let Some(info) = folder(place.join("info"))? else {
        return Ok(Vec::new());
    };
    let Some(text) = read(&info.join("alternates"), MAX_ALTERNATES)? else {
        return Ok(Vec::new());
    };
    let text = std::str::from_utf8(&text).map_err(|_| Error::Damaged)?;
    let lines = text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    lines
        .map(|line| {
            budget.check()?;
            local_folder(&place.join(line), place)
        })
        .collect()
}

/// Reads a loose object: its kind, its size and its content, compressed together.
fn inflate(zlib: &mut Inflate, packed: &[u8], max: u64) -> Result<(Kind, Vec<u8>)> {
    let mut start = [0; MAX_LOOSE_HEADER];
    zlib.reset();
    let damaged = |_| Error::Damaged;
    let (_, _, len) = zlib.prefix(packed, &mut start).map_err(damaged)?;
    let start = &start[..len];
    let end = start.iter().position(|b| *b == 0).ok_or(Error::Damaged)?;
    let header = std::str::from_utf8(&start[..end]).map_err(|_| Error::Damaged)?;
    let (kind, size) = header.split_once(' ').ok_or(Error::Damaged)?;
    let kind = Kind::from_bytes(kind.as_bytes()).map_err(damaged)?;
    let size: u64 = size.parse().map_err(|_| Error::Damaged)?;
    if size > max {
        return Err(Error::TooLong);
    }
    let size = usize::try_from(size).map_err(|_| Error::TooLong)?;
    // From the beginning, since the content goes on from the header without a cut.
    let mut whole = vec![0; end + 1 + size];
    zlib.reset();
    let (status, _, len) = zlib.once(packed, &mut whole).map_err(damaged)?;
    if status != Status::StreamEnd || len != whole.len() {
        return Err(Error::Damaged);
    }
    whole.drain(..=end);
    Ok((kind, whole))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::endless;

    #[test]
    fn objects_are_only_borrowed_from_a_folder_of_a_drive() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("objects/info")).unwrap();
        std::fs::create_dir(dir.path().join("other")).unwrap();
        // The reason tells a path that is refused from one that was looked for.
        for (from, expected) in [
            ("../other", Ok(())),
            ("../missing", Err(Error::Damaged)),
            (r"\\server\share", Err(Error::Elsewhere)),
            ("//server/share", Err(Error::Elsewhere)),
            (r"\\?\UNC\server\share", Err(Error::Elsewhere)),
            (r"\\.\pipe\x", Err(Error::Elsewhere)),
        ] {
            std::fs::write(dir.path().join("objects/info/alternates"), from).unwrap();
            let open = Objects::open(dir.path(), &endless()).map(|_| ());
            assert_eq!(open, expected, "{from}");
        }
    }
}
