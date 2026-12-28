//! What a tracked thing is, as git writes it.

pub(crate) const FILE: u32 = 0o100_644;
pub(crate) const EXECUTABLE: u32 = 0o100_755;
pub(crate) const LINK: u32 = 0o120_000;
/// The commit of a submodule.
pub(crate) const COMMIT: u32 = 0o160_000;
pub(crate) const TREE: u32 = 0o040_000;

/// One of the modes of git for `mode`, which old repositories write in more ways.
pub(crate) fn known(mode: u32) -> Option<u32> {
    match mode & 0o170_000 {
        0o100_000 if mode & 0o100 != 0 => Some(EXECUTABLE),
        0o100_000 => Some(FILE),
        LINK => Some(LINK),
        COMMIT => Some(COMMIT),
        TREE => Some(TREE),
        _ => None,
    }
}

pub(crate) fn is_file(mode: u32) -> bool {
    matches!(mode, FILE | EXECUTABLE)
}
