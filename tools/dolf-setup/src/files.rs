//! Replacing and removing the files of the program, which may be running.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

/// Ends the name of a file that was replaced while it ran.
const OLD: &str = ".old";
/// Ends the name of a file that is not whole yet.
const NEW: &str = ".new";

fn with_end(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    name.into()
}

/// Puts `content` in `path`. Windows does not write over a program that runs, but renames it: it
/// goes on until it is closed, and the next start is the new one. If anything fails, what was
/// there stays.
pub(crate) fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let new = with_end(path, NEW);
    fs::write(&new, content)?;
    let old = with_end(path, &format!(".{}{OLD}", std::process::id()));
    let had_one = path.exists();
    if had_one {
        fs::rename(path, &old)?;
    }
    if let Err(err) = fs::rename(&new, path) {
        if had_one {
            let _ = fs::rename(&old, path);
        }
        let _ = fs::remove_file(&new);
        return Err(err);
    }
    let _ = fs::remove_file(&old);
    Ok(())
}

/// Removes what [`replace`] left of `path` in earlier installs. One that still runs stays.
pub(crate) fn sweep(path: &Path) {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return;
    };
    let name = name.to_string_lossy();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let other = entry.file_name();
        let other = other.to_string_lossy();
        let rest = other.strip_prefix(&*name).unwrap_or_default();
        if rest == NEW || (rest.starts_with('.') && rest.ends_with(OLD)) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Whether the program in `path` runs now: Windows then refuses to open it for writing.
pub(crate) fn is_running(path: &Path) -> bool {
    path.exists() && fs::OpenOptions::new().write(true).open(path).is_err()
}

/// Removes `path`; it is fine if it is not there.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// Removes the folder `path` if it is empty. For a few milliseconds after a program that has just
/// ended is removed, Windows may show it with another name: that is waited for.
pub(crate) fn remove_empty(path: &Path) {
    for _ in 0..10 {
        match fs::remove_dir(path) {
            Err(err) if err.kind() == io::ErrorKind::DirectoryNotEmpty => {
                thread::sleep(Duration::from_millis(20));
            }
            _ => return,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
