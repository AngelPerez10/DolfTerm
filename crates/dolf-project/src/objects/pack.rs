//! Packs of objects, read with `gix-pack`.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use dolf_platform::{drives, links};
use gix_hash::{Kind as Hash, oid};
use gix_object::Kind;
use gix_pack::cache::Never;
use gix_pack::data::decode::{entry, header};
use gix_pack::{data, index};
use gix_zlib::Inflate;

use crate::budget::Budget;
use crate::error::{Error, Result};
use crate::files::{folder, plain};

/// Packs of a repository. Git joins them long before.
const MAX_PACKS: usize = 1_000;
/// Things listed in the folder of the packs.
const MAX_LISTED: usize = 20_000;
/// Differences that make up one object: git leaves 50, or 250 if asked. Each one may copy the
/// whole object, and applying them cannot be cancelled.
const MAX_DELTAS: u32 = 256;
/// Bytes that those differences may write, all of them: some 0.2 seconds.
const MAX_WORK: u64 = 1024 * 1024 * 1024;
/// Memory that `gix-pack` may take at once. It needs twice the longest object of a chain and its
/// differences.
const MAX_MEMORY: usize = 64 * 1024 * 1024;

pub(super) struct Packs {
    /// The newest first: what was just committed is there.
    all: Vec<Pack>,
}

enum Pack {
    Closed(PathBuf),
    /// Boxed: the table of an index takes 1 KiB.
    Open(Box<(index::File<gix_pack::MMap>, data::File<gix_pack::MMap>)>),
    /// Damaged, a link or without its other half.
    Useless,
}

impl Packs {
    /// The packs of `places`, still closed.
    pub(super) fn list(places: &[PathBuf], budget: &Budget<'_>) -> Result<Self> {
        let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
        for place in places {
            let Some(folder) = folder(place.join("pack"))? else {
                continue;
            };
            let entries = std::fs::read_dir(folder).map_err(|_| Error::Io)?;
            for (n, entry) in entries.enumerate() {
                budget.check_some(n)?;
                // The first error ends it: the next one could be the same, without end.
                let entry = entry.map_err(|_| Error::Io)?;
                let path = entry.path();
                if n == MAX_LISTED || found.len() == MAX_PACKS {
                    return Err(Error::TooLong);
                }
                if path.extension().is_some_and(|e| e == "idx") {
                    let modified = entry.metadata().and_then(|m| m.modified());
                    found.push((modified.unwrap_or(SystemTime::UNIX_EPOCH), path));
                }
            }
        }
        // They are read through a mapping: if the drive went away, the process would die.
        // The letter is the one of where they are, past the links on the way to the repository.
        let stays = |p: &PathBuf| links::resolve(p).is_some_and(|p| drives::is_fixed(&p));
        if !found.is_empty() && !places.iter().all(stays) {
            return Err(Error::Unsupported);
        }
        found.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
        Ok(Self {
            all: found.into_iter().map(|(_, p)| Pack::Closed(p)).collect(),
        })
    }

    pub(super) fn read(
        &mut self,
        id: &oid,
        max: u64,
        inflate: &mut Inflate,
    ) -> Result<Option<(Kind, Vec<u8>)>> {
        for pack in &mut self.all {
            if let Pack::Closed(path) = pack {
                *pack = open(path).map_or(Pack::Useless, |p| Pack::Open(Box::new(p)));
            }
            let Pack::Open(open) = pack else { continue };
            let (index, data) = &**open;
            if let Some(at) = index.lookup(id) {
                return extract(index, data, at, max, inflate).map(Some);
            }
        }
        Ok(None)
    }
}

fn open(path: &Path) -> Option<(index::File<gix_pack::MMap>, data::File<gix_pack::MMap>)> {
    let packed = path.with_extension("pack");
    for file in [path, &packed] {
        if !plain(file).ok()??.is_file() {
            return None;
        }
    }
    let index = index::File::at(path, Hash::Sha1).ok()?;
    let data = data::File::at(&packed, Hash::Sha1).ok()?;
    Some((index, data.with_alloc_limit_bytes(Some(MAX_MEMORY))))
}

fn extract(
    index: &index::File<gix_pack::MMap>,
    data: &data::File<gix_pack::MMap>,
    at: u32,
    max: u64,
    inflate: &mut Inflate,
) -> Result<(Kind, Vec<u8>)> {
    let damaged = |_| Error::Damaged;
    let entry = data
        .entry(index.pack_offset_at_index(at))
        .map_err(damaged)?;
    // A difference may name its base by its id, but always in the same pack.
    let base = |id: &oid| {
        let at = index.lookup(id).map(|at| index.pack_offset_at_index(at));
        at.map(|offset| data.entry(offset)).transpose()
    };
    let size = data
        .decode_header(entry.clone(), inflate, &|id| {
            Ok(base(id)?.map(header::ResolvedBase::InPack))
        })
        .map_err(damaged)?;
    if size.object_size > max || is_too_much(size.object_size, size.num_deltas) {
        return Err(Error::TooLong);
    }
    let mut out = Vec::new();
    let whole = data
        .decode_entry(
            entry,
            &mut out,
            inflate,
            &|id, _| Ok(base(id)?.map(entry::ResolvedBase::InPack)),
            &mut Never,
        )
        .map_err(damaged)?;
    let size = usize::try_from(whole.object_size).map_err(|_| Error::TooLong)?;
    if size > out.len() {
        return Err(Error::Damaged);
    }
    out.truncate(size);
    Ok((whole.kind, out))
}

/// Whether applying this many `deltas` to an object of `size` bytes takes too long.
fn is_too_much(size: u64, deltas: u32) -> bool {
    deltas > MAX_DELTAS || size.saturating_mul(deltas.into()) > MAX_WORK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chain_is_as_long_as_its_object_is_short() {
        let mib = 1024 * 1024;
        assert!(
            !is_too_much(16 * mib, 50),
            "what git leaves, of the longest text"
        );
        assert!(!is_too_much(4 * mib, 250));
        assert!(is_too_much(16 * mib, 250));
        assert!(is_too_much(1, MAX_DELTAS + 1));
        assert!(is_too_much(u64::MAX, 2));
    }
}
