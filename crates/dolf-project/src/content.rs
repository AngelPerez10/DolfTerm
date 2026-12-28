//! A file as git would store it.

use std::io::Read;

use gix_hash::ObjectId;

use crate::error::{Error, Result};

/// Bytes that git looks at to tell text from binary.
pub(crate) const BINARY_LOOK: u64 = 8000;
/// Longest file that is read whole to know whether it changed.
pub(crate) const MAX_WHOLE: u64 = 16 * 1024 * 1024;
/// Bytes of a file in memory while its id is worked out.
const PART: usize = 256 * 1024;
/// Longest pointer of Git LFS.
pub(crate) const MAX_LFS_POINTER: u64 = 1024;

/// What git does to the ends of line of a file before storing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Eol {
    Keep,
    /// CRLF becomes LF.
    Text,
    /// Like `Text`, if the content looks like text and was not stored with CRLF already.
    Auto,
    /// `Auto` or `Keep`: it depends on a setting that is not read.
    Unknown,
}

/// Whether git takes `bytes` for binary, unless the attributes say otherwise.
pub(crate) fn is_binary(bytes: &[u8]) -> bool {
    let start = usize::try_from(BINARY_LOOK).unwrap_or(usize::MAX);
    bytes.iter().take(start).any(|b| *b == 0)
}

/// Whether git changes the ends of line of `bytes`: `Text` if it does, `Keep` if not, and
/// `Unknown` if the setting that is not read decides it. `stored_crlf` says whether what was
/// stored before has CRLF.
pub(crate) fn settle(
    bytes: &[u8],
    eol: Eol,
    stored_crlf: impl FnOnce() -> Result<bool>,
) -> Result<Eol> {
    let changed = match eol {
        Eol::Keep | Eol::Text => return Ok(eol),
        Eol::Auto => Eol::Text,
        Eol::Unknown => Eol::Unknown,
    };
    let is_changed = has_text_crlf(bytes) && !stored_crlf()?;
    Ok(if is_changed { changed } else { Eol::Keep })
}

/// `bytes` with the ends of line that git would store, once they are settled.
pub(crate) fn to_stored(bytes: Vec<u8>, eol: Eol) -> Vec<u8> {
    if eol != Eol::Text {
        return bytes;
    }
    let mut stored = Vec::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        match line.strip_suffix(b"\r\n") {
            Some(text) => {
                stored.extend_from_slice(text);
                stored.push(b'\n');
            }
            None => stored.extend_from_slice(line),
        }
    }
    stored
}

/// Whether `bytes` look like text and have some CRLF. A lone CR, a zero or too many control
/// characters are not text: this is not the rule of [`is_binary`].
pub(crate) fn has_text_crlf(bytes: &[u8]) -> bool {
    let (mut crlf, mut printable, mut control) = (false, 0_usize, 0_usize);
    // The mark of the end of a DOS file does not count.
    let end = bytes.strip_suffix(b"\x1a").unwrap_or(bytes);
    for (i, byte) in end.iter().enumerate() {
        match byte {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => crlf = true,
            b'\r' | 0 => return false,
            b'\n' => {}
            8 | b'\t' | 0x0c | 0x1b => printable += 1,
            0..0x20 | 0x7f => control += 1,
            _ => printable += 1,
        }
    }
    crlf && printable / 128 >= control
}

/// The id of a file with this content.
pub(crate) fn blob_id(bytes: &[u8]) -> Result<ObjectId> {
    stream_id(bytes, bytes.len() as u64, || Ok(()))
}

/// The id of a file with the `size` bytes of `content`, of any size: not all of it is in memory.
pub(crate) fn stream_id(
    mut content: impl Read,
    size: u64,
    check: impl Fn() -> Result<()>,
) -> Result<ObjectId> {
    let mut hasher = gix_hash::hasher(gix_hash::Kind::Sha1);
    hasher.update(format!("blob {size}\0").as_bytes());
    let mut left = size;
    let mut part = vec![0; PART.min(usize::try_from(size).unwrap_or(PART))];
    while left > 0 {
        check()?;
        let len = content.read(&mut part).map_err(|_| Error::Io)?;
        // Another program is writing it.
        left = left.checked_sub(len as u64).ok_or(Error::Io)?;
        if len == 0 {
            return Err(Error::Io);
        }
        hasher.update(&part[..len]);
    }
    hasher.try_finalize().map_err(|_| Error::Damaged)
}

/// The size that a pointer of Git LFS says, if `bytes` are one.
pub(crate) fn lfs_size(bytes: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    if !lines
        .next()?
        .starts_with("version https://git-lfs.github.com/spec/")
    {
        return None;
    }
    lines.find_map(|l| l.strip_prefix("size ")?.parse().ok())
}

/// The pointer to a content of `size` bytes, with something else instead of its hash: against
/// another pointer, as many lines change as with the real one.
pub(crate) fn lfs_pointer(size: u64) -> Vec<u8> {
    format!("version https://git-lfs.github.com/spec/v1\noid unknown\nsize {size}\n").into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(text: &[u8], eol: Eol, before_had_crlf: bool) -> Vec<u8> {
        let eol = settle(text, eol, || Ok(before_had_crlf)).unwrap();
        to_stored(text.to_vec(), eol)
    }

    #[test]
    fn crlf_becomes_lf_only_where_git_does_it() {
        let text = b"a\r\nb\r\n\r\nc\r";
        assert_eq!(stored(text, Eol::Keep, false), text);
        assert_eq!(stored(text, Eol::Text, true), b"a\nb\n\nc\r");
        // A lone CR: not text.
        assert_eq!(stored(text, Eol::Auto, false), text);
        assert_eq!(stored(b"a\r\nb\n", Eol::Auto, false), b"a\nb\n");
        assert_eq!(stored(b"a\r\nb\n", Eol::Auto, true), b"a\r\nb\n");
        assert_eq!(stored(b"a\r\n\0", Eol::Auto, false), b"a\r\n\0");
        assert_eq!(stored(b"\x01\x02\r\n", Eol::Auto, false), b"\x01\x02\r\n");
        assert_eq!(stored(b"a\r\n\x1a", Eol::Auto, false), b"a\n\x1a");
        assert_eq!(stored(b"", Eol::Text, false), b"");
        assert_eq!(stored(b"\r\r\n\r", Eol::Text, false), b"\r\n\r");
    }

    #[test]
    fn what_was_stored_is_only_asked_when_it_matters() {
        let never = || Err(Error::Missing);
        assert_eq!(settle(b"a\n", Eol::Auto, never), Ok(Eol::Keep));
        assert_eq!(settle(b"a\r\n", Eol::Text, never), Ok(Eol::Text));
        assert_eq!(settle(b"a\r\n", Eol::Auto, never), Err(Error::Missing));
        assert_eq!(settle(b"a\n", Eol::Unknown, never), Ok(Eol::Keep));
    }

    #[test]
    fn a_setting_that_is_not_read_only_matters_if_there_is_something_to_change() {
        let settle = |bytes: &[u8], stored| settle(bytes, Eol::Unknown, || Ok(stored)).unwrap();
        assert_eq!(settle(b"a\r\n", false), Eol::Unknown);
        assert_eq!(settle(b"a\r\n", true), Eol::Keep);
        assert_eq!(settle(b"a\r\n\0", false), Eol::Keep);
    }

    #[test]
    fn ids_are_those_of_git() {
        let empty = blob_id(b"").unwrap().to_string();
        assert_eq!(empty, "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
        let hello = blob_id(b"hello\n").unwrap().to_string();
        assert_eq!(hello, "ce013625030ba8dba906f756967f9e9ca394464a");
    }

    #[test]
    fn a_pointer_says_the_size_of_the_content() {
        let pointer = b"version https://git-lfs.github.com/spec/v1\noid sha256:00\nsize 123\n";
        assert_eq!(lfs_size(pointer), Some(123));
        assert_eq!(lfs_size(b"size 123\n"), None);
        assert_eq!(lfs_size(b""), None);
        assert_eq!(lfs_size(&lfs_pointer(7)), Some(7));
    }
}
