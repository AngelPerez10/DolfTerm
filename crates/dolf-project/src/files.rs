//! Opens files without leaving this computer (security rule S29).

use std::fs::{File, Metadata};
use std::io::{ErrorKind, Read};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::budget::Budget;
use crate::error::{Error, Result};

/// Whether the content is on this computer, and not only in the cloud: opening it would
/// download it.
pub(crate) fn is_here(meta: &Metadata) -> bool {
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    meta.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) == 0
}

/// What `path` itself is, or `None` if there is nothing. A link (symbolic link or junction) is
/// an error, because it may lead to `\\server\share`, and so is what is only in the cloud.
///
/// Only the last component is looked at, as in `dolf_platform::git` (D61): [`below`] looks at
/// the others.
pub(crate) fn plain(path: &Path) -> Result<Option<Metadata>> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(None);
        }
        Err(_) => return Err(Error::Io),
    };
    if meta.is_symlink() || !is_here(&meta) {
        return Err(Error::Elsewhere);
    }
    Ok(Some(meta))
}

/// `base` followed by the folders of `relative` (with `/`), or `None` if one is missing. None of
/// them may be a link.
pub(crate) fn below(base: &Path, relative: &str, budget: &Budget<'_>) -> Result<Option<PathBuf>> {
    let mut at = base.to_path_buf();
    for name in relative.split('/') {
        // A hostile path has thousands of them.
        budget.check()?;
        match folder(at.join(name))? {
            Some(next) => at = next,
            None => return Ok(None),
        }
    }
    Ok(Some(at))
}

/// `path`, or `None` if it is not a folder. It may not be a link.
pub(crate) fn folder(path: PathBuf) -> Result<Option<PathBuf>> {
    let is_folder = plain(&path)?.is_some_and(|m| m.is_dir());
    Ok(is_folder.then_some(path))
}

/// The content of a plain file of at most `max` bytes, or `None` if there is none.
pub(crate) fn read(path: &Path, max: u64) -> Result<Option<Vec<u8>>> {
    Ok(read_dated(path, max)?.map(|(bytes, _)| bytes))
}

/// [`read`], and what the file is.
pub(crate) fn read_dated(path: &Path, max: u64) -> Result<Option<(Vec<u8>, Metadata)>> {
    let Some(meta) = plain(path)?.filter(Metadata::is_file) else {
        return Ok(None);
    };
    if meta.len() > max {
        return Err(Error::TooLong);
    }
    let file = File::open(path).map_err(|_| Error::Io)?;
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0) + 1);
    file.take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Io)?;
    if bytes.len() as u64 > max {
        return Err(Error::TooLong);
    }
    Ok(Some((bytes, meta)))
}

/// The first `max` bytes of a plain file.
pub(crate) fn read_start(path: &Path, max: u64) -> Result<Vec<u8>> {
    if !plain(path)?.is_some_and(|m| m.is_file()) {
        return Err(Error::Io);
    }
    let mut bytes = Vec::new();
    let file = File::open(path).map_err(|_| Error::Io)?;
    let read = file.take(max).read_to_end(&mut bytes);
    read.map(|_| bytes).map_err(|_| Error::Io)
}
