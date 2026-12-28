//! Safe executable resolution and Windows command-line construction.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use crate::system::SystemView;

/// Errors raised while resolving an executable or building a command line.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CommandError {
    /// An argument or program path contains a NUL character.
    #[error("command contains an interior NUL character")]
    InteriorNul,
    /// A non-absolute path with directory components (or a drive-relative path) was given.
    #[error("relative executable paths are not allowed")]
    RelativePath,
    /// Only `.exe` and `.com` files may be launched (batch files are refused on purpose).
    #[error("only .exe and .com executables are supported")]
    UnsupportedExtension,
    /// The program path contains characters that are unsafe in a command line (a quote or a `:` in a name).
    #[error("program path contains invalid characters")]
    InvalidProgram,
    /// No matching executable was found.
    #[error("executable not found")]
    NotFound,
}

const BACKSLASH: u16 = b'\\' as u16;

const QUOTE: u16 = b'"' as u16;

const SPACE: u16 = b' ' as u16;

const TAB: u16 = b'\t' as u16;

fn push_quoted(arg: &[u16], force: bool, out: &mut Vec<u16>) {
    let needs =
        force || arg.is_empty() || arg.iter().any(|&c| c == QUOTE || c == SPACE || c == TAB);
    if !needs {
        out.extend_from_slice(arg);
        return;
    }
    out.push(QUOTE);
    let mut backslashes = 0usize;
    for &c in arg {
        match c {
            BACKSLASH => backslashes += 1,
            QUOTE => {
                out.extend(std::iter::repeat_n(BACKSLASH, backslashes * 2 + 1));
                out.push(QUOTE);
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n(BACKSLASH, backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n(BACKSLASH, backslashes * 2));
    out.push(QUOTE);
}

/// Appends `arg` to `out` quoted so that `CommandLineToArgvW` / the MSVC runtime parse it back unchanged.
pub fn quote_arg(arg: &OsStr, out: &mut Vec<u16>) {
    let wide: Vec<u16> = arg.encode_wide().collect();
    push_quoted(&wide, false, out);
}

/// Builds a NUL-terminated command line: `argv[0]` is `program` (always quoted, verbatim), followed by `args`.
///
/// # Errors
/// [`CommandError::InteriorNul`] if the program or any argument contains a NUL character, and any
/// error of [`validate_program`].
pub fn build_command_line(program: &Path, args: &[OsString]) -> Result<Vec<u16>, CommandError> {
    let mut line = Vec::new();
    let prog: Vec<u16> = program.as_os_str().encode_wide().collect();
    if prog.contains(&0) {
        return Err(CommandError::InteriorNul);
    }
    validate_program(program)?;
    // argv[0] has no escape processing in `CommandLineToArgvW`: write it verbatim in quotes
    // (`validate_program` guarantees it contains no quote character).
    line.push(QUOTE);
    line.extend_from_slice(&prog);
    line.push(QUOTE);
    for arg in args {
        let wide: Vec<u16> = arg.encode_wide().collect();
        if wide.contains(&0) {
            return Err(CommandError::InteriorNul);
        }
        line.push(SPACE);
        push_quoted(&wide, false, &mut line);
    }
    line.push(0);
    Ok(line)
}

/// Checks that `program` is safe to place verbatim in `argv[0]`.
///
/// The path must be absolute, contain no `"`, have no `:` inside a normal component (a drive
/// prefix is a separate component; `:` elsewhere means an NTFS alternate data stream) and end
/// in `.exe` or `.com`.
///
/// # Errors
/// [`CommandError::RelativePath`] when not absolute, [`CommandError::InvalidProgram`] for a quote
/// or a `:` in a name, [`CommandError::UnsupportedExtension`] for anything but `.exe`/`.com`.
pub fn validate_program(program: &Path) -> Result<(), CommandError> {
    if !program.is_absolute() {
        return Err(CommandError::RelativePath);
    }
    if program.as_os_str().encode_wide().any(|c| c == QUOTE) {
        return Err(CommandError::InvalidProgram);
    }
    let has_colon = program.components().any(|c| match c {
        Component::Normal(name) => name.encode_wide().any(|u| u == u16::from(b':')),
        _ => false,
    });
    if has_colon {
        return Err(CommandError::InvalidProgram);
    }
    match program.extension() {
        Some(ext) if is_supported_ext(ext) => Ok(()),
        _ => Err(CommandError::UnsupportedExtension),
    }
}

fn is_supported_ext(ext: &OsStr) -> bool {
    ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("com")
}

fn with_suffix(name: &OsStr, suffix: &str) -> OsString {
    let mut s = name.to_owned();
    s.push(suffix);
    s
}

/// Resolves `name` to an absolute `.exe`/`.com` path without ever consulting the current directory.
///
/// # Errors
/// [`CommandError::RelativePath`] for non-absolute paths with separators or a drive prefix,
/// [`CommandError::UnsupportedExtension`] for anything but `.exe`/`.com`, [`CommandError::NotFound`]
/// when no candidate exists, [`CommandError::InteriorNul`] for NUL characters and
/// [`CommandError::InvalidProgram`] for quotes or alternate-data-stream syntax. Every result passes
/// [`validate_program`].
pub fn resolve_executable(name: &OsStr, view: &dyn SystemView) -> Result<PathBuf, CommandError> {
    let resolved = resolve_unvalidated(name, view)?;
    validate_program(&resolved)?;
    Ok(resolved)
}

fn resolve_unvalidated(name: &OsStr, view: &dyn SystemView) -> Result<PathBuf, CommandError> {
    let wide: Vec<u16> = name.encode_wide().collect();
    if wide.contains(&0) {
        return Err(CommandError::InteriorNul);
    }
    let path = Path::new(name);
    if path.is_absolute() {
        return resolve_absolute(path, view);
    }
    if !is_bare_name(&wide) {
        return Err(CommandError::RelativePath);
    }
    // The extension (if any) must be supported before any lookup happens.
    let candidates: Vec<OsString> = match path.extension() {
        Some(ext) if is_supported_ext(ext) => vec![name.to_owned()],
        Some(_) => return Err(CommandError::UnsupportedExtension),
        None => vec![with_suffix(name, ".exe"), with_suffix(name, ".com")],
    };
    for dir in absolute_path_dirs(view) {
        for cand in &candidates {
            let full = dir.join(cand);
            if view.is_file(&full) {
                return Ok(full);
            }
        }
    }
    Err(CommandError::NotFound)
}

/// Whether `wide` is a bare file name: no `\`, `/` or `:` (so no directory, drive-relative or
/// stream syntax such as `\x`, `C:x`, `.\x`, `sub/x`).
fn is_bare_name(wide: &[u16]) -> bool {
    !wide
        .iter()
        .any(|&c| c == BACKSLASH || c == u16::from(b'/') || c == u16::from(b':'))
}

/// The absolute directories of `PATH`, in order. Empty, `.` and relative entries are skipped,
/// so the current directory is never searched.
#[must_use]
pub fn absolute_path_dirs(view: &dyn SystemView) -> Vec<PathBuf> {
    let Some(path_var) = view.env_var("PATH") else {
        return Vec::new();
    };
    std::env::split_paths(&path_var)
        .filter(|dir| dir.is_absolute())
        .collect()
}

/// Extensions of the files [`is_on_path`] accepts: executables and the shims npm installs.
const DETECT_EXTENSIONS: [&str; 5] = [".exe", ".com", ".cmd", ".bat", ".ps1"];

/// Whether a program called `name` is installed in an absolute directory of `PATH`.
///
/// Only detects: it asks `view` whether `name` plus `.exe`, `.com`, `.cmd`, `.bat` or `.ps1`
/// exists (npm installs CLIs as `.cmd` shims) and never opens or runs the file. `name` must be
/// a bare file name (no separators, drive or NUL); anything else is `false`. The current
/// directory and relative `PATH` entries are never searched.
#[must_use]
pub fn is_on_path(name: &OsStr, view: &dyn SystemView) -> bool {
    let wide: Vec<u16> = name.encode_wide().collect();
    if wide.is_empty() || wide.contains(&0) || !is_bare_name(&wide) {
        return false;
    }
    absolute_path_dirs(view).iter().any(|dir| {
        DETECT_EXTENSIONS
            .iter()
            .any(|ext| view.is_file(&dir.join(with_suffix(name, ext))))
    })
}

fn resolve_absolute(path: &Path, view: &dyn SystemView) -> Result<PathBuf, CommandError> {
    match path.extension() {
        Some(ext) if is_supported_ext(ext) => {
            if view.is_file(path) {
                Ok(path.to_owned())
            } else {
                Err(CommandError::NotFound)
            }
        }
        Some(_) => Err(CommandError::UnsupportedExtension),
        None => {
            // As given first; an extensionless file is then refused by the extension rule.
            if view.is_file(path) {
                return Err(CommandError::UnsupportedExtension);
            }
            let exe = PathBuf::from(with_suffix(path.as_os_str(), ".exe"));
            if view.is_file(&exe) {
                Ok(exe)
            } else {
                Err(CommandError::NotFound)
            }
        }
    }
}

#[cfg(test)]
mod tests;
