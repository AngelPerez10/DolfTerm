//! What a shell tells the terminal: the folder it is in (`OSC 7`, `OSC 9;9`) and that it is back
//! at its prompt (`OSC 133`).
//!
//! Any program can write these, so a folder is only text to look at: it is checked here and
//! nothing is ever run with it.

use std::fmt;
use std::path::PathBuf;

use crate::sanitize::is_plain;

/// The reports of a shell since the last take, coalesced.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ShellReport {
    /// The latest folder: a path with a drive letter, `\` between names and nothing to resolve.
    pub folder: Option<PathBuf>,
    /// A command ended, or a prompt was shown.
    pub prompt: bool,
}

impl fmt::Debug for ShellReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShellReport")
            .field("folder", &self.folder.is_some())
            .field("prompt", &self.prompt)
            .finish()
    }
}

impl ShellReport {
    pub(super) fn folder(folder: PathBuf) -> ShellReport {
        ShellReport {
            folder: Some(folder),
            prompt: false,
        }
    }

    /// Adds `later` to the report in `slot` (or fills it).
    pub fn merge_into(slot: &mut Option<ShellReport>, later: ShellReport) {
        let report = slot.get_or_insert_default();
        report.prompt |= later.prompt;
        if later.folder.is_some() {
            report.folder = later.folder;
        }
    }
}

/// `;"C:\folder"` or `;C:\folder`, what follows `9;9`.
pub(super) fn parse_conemu_folder(rest: &[u8]) -> Option<ShellReport> {
    let path = std::str::from_utf8(rest.strip_prefix(b";")?).ok()?;
    let bare = path.strip_prefix('"').and_then(|p| p.strip_suffix('"'));
    folder(bare.unwrap_or(path)).map(ShellReport::folder)
}

/// `;file://host/C:/folder`, what follows `7`, with `%XX` for any byte.
///
/// Only this computer's: a shell at the other end of `ssh` names its own host.
pub(super) fn parse_folder_url(rest: &[u8]) -> Option<ShellReport> {
    let url = rest.strip_prefix(b";file://")?;
    let slash = url.iter().position(|&b| b == b'/')?;
    let (host, path) = url.split_at(slash);
    if !host.is_empty() && !host.eq_ignore_ascii_case(b"localhost") {
        return None;
    }
    let path = String::from_utf8(percent_decode(&path[1..])?).ok()?;
    folder(&path).map(ShellReport::folder)
}

/// `;A` (a prompt starts) or `;D` (a command ended), with whatever parameters follow. The other
/// marks change nothing here.
pub(super) fn parse_mark(rest: &[u8]) -> Option<ShellReport> {
    let mark = rest.strip_prefix(b";")?.split(|&b| b == b';').next()?;
    matches!(mark, b"A" | b"D").then_some(ShellReport {
        folder: None,
        prompt: true,
    })
}

fn percent_decode(text: &[u8]) -> Option<Vec<u8>> {
    let digit = |b: Option<&u8>| char::from(*b?).to_digit(16);
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.iter();
    while let Some(&b) = bytes.next() {
        out.push(if b == b'%' {
            let byte = digit(bytes.next())? * 16 + digit(bytes.next())?;
            u8::try_from(byte).ok()?
        } else {
            b
        });
    }
    Some(out)
}

/// `text` as a folder, if it is one on a drive: a network path would send the user's credentials
/// to a server, and `..`, a stream, a character that hides others or an ending that Windows
/// takes out (a dot, a space) could say one folder and mean another.
fn folder(text: &str) -> Option<PathBuf> {
    let (drive, path) = text.split_at_checked(2)?;
    let letter = drive.strip_suffix(':')?;
    if !letter.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let names = path.strip_prefix(['\\', '/'])?;
    let mut folder = format!("{}:\\", letter.to_ascii_uppercase());
    for name in names.split(['\\', '/']).filter(|name| !name.is_empty()) {
        let odd = |c: char| r#"<>:"|?*"#.contains(c) || !is_plain(c);
        if name.ends_with(['.', ' ']) || name.chars().any(odd) {
            return None;
        }
        if !folder.ends_with('\\') {
            folder.push('\\');
        }
        folder.push_str(name);
    }
    Some(PathBuf::from(folder))
}

#[cfg(test)]
mod tests;
