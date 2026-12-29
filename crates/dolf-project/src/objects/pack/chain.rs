//! Builds an object of a pack out of its chain of differences.
//!
//! It is not left to `gix-pack` because that cannot be cancelled, and because it reads each
//! stream up to wherever it ends: in a pack made for it, those of a chain share a tail that is
//! gone over hundreds of times. Here every part has a limit that is known before doing it.

use gix_hash::oid;
use gix_object::Kind;
use gix_pack::data;
use gix_pack::data::entry::Header;
use gix_zlib::{Inflate, Status};

use super::delta::Delta;
use crate::budget::Budget;
use crate::error::{Error, Result};
use crate::objects::most_packed;

/// Differences that make up one object: git leaves 50, or 250 if asked.
const MAX_DELTAS: usize = 256;
/// Bytes that those differences may write, all of them: each one writes a whole object, which is
/// not the last one and may be much longer.
const MAX_WORK: usize = 1024 * 1024 * 1024;
/// Memory for the differences, and for the two objects that each of them goes between.
const MAX_MEMORY: usize = 64 * 1024 * 1024;

type File = data::File<gix_pack::MMap>;

/// The object at `entry`, of at most `max` bytes. `base` finds the one that a difference names by
/// its id.
pub(super) fn read(
    data: &File,
    mut entry: data::Entry,
    base: impl Fn(&oid) -> Option<data::Entry>,
    max: u64,
    inflate: &mut Inflate,
    budget: &Budget<'_>,
) -> Result<(Kind, Vec<u8>)> {
    let mut deltas: Vec<Delta> = Vec::new();
    let (mut held, mut longest, mut work) = (0_usize, 0, 0_usize);
    let (kind, mut object) = loop {
        budget.check()?;
        let size = entry.decompressed_size;
        let whole = entry.header.as_kind();
        if whole.is_some() && deltas.is_empty() && size > max {
            return Err(Error::TooLong);
        }
        let size = usize::try_from(size).map_err(|_| Error::TooLong)?;
        held = held.saturating_add(size);
        if held > MAX_MEMORY {
            return Err(Error::TooLong);
        }
        let content = content(data, &entry, size, inflate)?;
        if let Some(kind) = whole {
            break (kind, content);
        }
        let delta = Delta::new(content)?;
        if deltas.is_empty() && delta.len as u64 > max {
            return Err(Error::TooLong);
        }
        longest = delta.len.max(longest);
        work = work.saturating_add(delta.len);
        let memory = longest.saturating_mul(2).saturating_add(held);
        if deltas.len() == MAX_DELTAS || work > MAX_WORK || memory > MAX_MEMORY {
            return Err(Error::TooLong);
        }
        deltas.push(delta);
        let next = match entry.header {
            Header::OfsDelta { base_distance } => entry
                .checked_base_pack_offset(base_distance)
                .and_then(|at| data.entry(at).ok()),
            Header::RefDelta { base_id } => base(&base_id),
            Header::Commit | Header::Tree | Header::Blob | Header::Tag => None,
        };
        entry = next.ok_or(Error::Damaged)?;
    };
    let mut before = Vec::new();
    for delta in deltas.iter().rev() {
        budget.check()?;
        std::mem::swap(&mut object, &mut before);
        delta.apply(&before, &mut object)?;
    }
    Ok((kind, object))
}

/// The `size` bytes of the stream of `entry`. One that takes more than any would to say them is
/// damaged: it could go on up to the end of the pack without giving a byte.
fn content(data: &File, entry: &data::Entry, size: usize, zlib: &mut Inflate) -> Result<Vec<u8>> {
    let packed = data.entry_slice(entry.data_offset..data.pack_end() as u64);
    let packed = packed.ok_or(Error::Damaged)?;
    let packed = &packed[..packed.len().min(most_packed(size))];
    let mut content = vec![0; size];
    zlib.reset();
    let end = zlib.once(packed, &mut content);
    match end.map_err(|_| Error::Damaged)? {
        (Status::StreamEnd, _, len) if len == size => Ok(content),
        _ => Err(Error::Damaged),
    }
}

#[cfg(test)]
mod tests;
