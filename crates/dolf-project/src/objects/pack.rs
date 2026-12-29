//! Packs of objects, read with `gix-pack`.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use dolf_platform::{drives, links};
use gix_hash::{Kind as Hash, oid};
use gix_object::Kind;
use gix_pack::cache::Never;
use gix_pack::data::decode::entry;
use gix_pack::{data, index};
use gix_zlib::Inflate;

use crate::budget::Budget;
use crate::error::{Error, Result};
use crate::files::{folder, plain};

mod chain;

/// Packs of a repository. Git joins them long before.
const MAX_PACKS: usize = 1_000;
/// Things listed in the folder of the packs.
const MAX_LISTED: usize = 20_000;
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
        budget: &Budget<'_>,
    ) -> Result<Option<(Kind, Vec<u8>)>> {
        for pack in &mut self.all {
            if let Pack::Closed(path) = pack {
                // It takes a while the first time: whatever watches the files looks at it.
                budget.check()?;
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
    let named = |id: &oid| base(id).ok().flatten();
    if chain::length(data, entry.clone(), named, inflate)? > max {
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use gix_hash::ObjectId;

    use super::*;
    use crate::Limits;
    use crate::budget::endless;

    #[test]
    fn no_pack_is_opened_once_the_reading_ends() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("pack")).unwrap();
        std::fs::write(dir.path().join("pack/x.idx"), "nonsense").unwrap();
        let mut packs = Packs::list(&[dir.path().to_path_buf()], &endless()).unwrap();
        let id = ObjectId::from([7; 20]);
        let mut read = |budget: &Budget<'_>| {
            let found = packs.read(&id, 1, &mut Inflate::default(), budget);
            found.map(|found| found.is_some())
        };
        let stopped = AtomicBool::new(true);
        let stopped = Budget::new(&Limits::default(), &stopped);
        assert_eq!(read(&stopped), Err(Error::Cancelled));
        assert_eq!(read(&endless()), Ok(false));
        // Already open, there is nothing to wait for.
        assert_eq!(read(&stopped), Ok(false));
    }
}
