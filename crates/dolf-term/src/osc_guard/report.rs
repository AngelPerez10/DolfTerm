//! The OSCs that speak to the app and not to the engine: which they are and what they say.

use super::progress::{Progress, parse_progress};
use super::shell::{ShellReport, parse_conemu_folder, parse_folder_url, parse_mark};

/// What one of them says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Report {
    Progress(Progress),
    Shell(ShellReport),
}

/// A family of them.
struct Family {
    /// The parameters it starts with.
    head: &'static [u8],
    /// Largest payload after the head and its `;`; a longer one is dropped.
    max: usize,
    parse: fn(&[u8]) -> Option<Report>,
}

/// As long as a path may be.
const MAX_FOLDER: usize = 4096;

const FAMILIES: [Family; 4] = [
    Family {
        head: b"9;4",
        max: 32,
        parse: |rest| parse_progress(rest).map(Report::Progress),
    },
    Family {
        head: b"9;9",
        max: MAX_FOLDER,
        parse: |rest| parse_conemu_folder(rest).map(Report::Shell),
    },
    Family {
        head: b"7",
        max: MAX_FOLDER,
        parse: |rest| parse_folder_url(rest).map(Report::Shell),
    },
    Family {
        head: b"133",
        max: 256,
        parse: |rest| parse_mark(rest).map(Report::Shell),
    },
];

/// The family of `payload` and what follows its head: nothing, or a `;` and the rest.
fn family(payload: &[u8]) -> Option<(&'static Family, &[u8])> {
    FAMILIES.iter().find_map(|family| {
        let rest = payload.strip_prefix(family.head)?;
        (rest.is_empty() || rest[0] == b';').then_some((family, rest))
    })
}

/// Whether `payload` (of a finished OSC) is for the app, whatever it says.
pub(super) fn is_report(payload: &[u8]) -> bool {
    family(payload).is_some()
}

/// What `payload` says; `None` if it is not for the app or makes no sense.
pub(super) fn parse(payload: &[u8]) -> Option<Report> {
    let (family, rest) = family(payload)?;
    (family.parse)(rest)
}

/// Largest payload of the OSC that starts as `payload`, if it is for the app.
pub(super) fn limit(payload: &[u8]) -> Option<usize> {
    family(payload).map(|(family, _)| family.head.len() + 1 + family.max)
}
