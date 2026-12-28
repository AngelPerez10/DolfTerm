//! Replacing and removing the files of the program, which may be running.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use dolf_platform::fsutil::{Staged, TMP_MARK};

/// Ends the name of a file that was replaced while it ran.
const OLD: &str = ".old";
/// `ERROR_SHARING_VIOLATION`: another program has the file, or runs it.
const IN_USE: i32 = 32;
/// `FILE_FLAG_DELETE_ON_CLOSE`.
const DELETE_ON_CLOSE: u32 = 0x0400_0000;

/// Whether `err` says that another program has the file.
pub(crate) fn is_in_use(err: &io::Error) -> bool {
    err.raw_os_error() == Some(IN_USE)
}

/// Creates the file `path` for this process alone, until it is dropped or the process ends: then
/// it is gone. While it lasts, for anyone else it [`is_in_use`].
pub(crate) fn lock(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    options.share_mode(0).custom_flags(DELETE_ON_CLOSE);
    options.open(path)
}

/// Puts in `folder` all of `files` (their names and contents), or none if one fails, whose name
/// comes with the error. All are whole on the disk before the first one changes.
pub(crate) fn replace_all(
    folder: &Path,
    files: &[(&'static str, &[u8])],
) -> Result<(), (&'static str, io::Error)> {
    let mut staged = Vec::new();
    for &(name, content) in files {
        let path = folder.join(name);
        let file = Staged::write(&path, content).map_err(|err| (name, err))?;
        staged.push((name, path, file));
    }
    let mut done = Vec::new();
    for (name, path, file) in staged {
        match Replaced::new(path, file) {
            Ok(replaced) => done.push(replaced),
            Err(err) => {
                done.iter().rev().for_each(Replaced::undo);
                return Err((name, err));
            }
        }
    }
    // One that still runs stays until a later install.
    let olds = done.iter().filter_map(|replaced| replaced.old.as_ref());
    olds.for_each(|old| drop(fs::remove_file(old)));
    Ok(())
}

/// A file that has its new content.
struct Replaced {
    path: PathBuf,
    /// Where the one that was there is.
    old: Option<PathBuf>,
}

impl Replaced {
    /// Windows does not write over a program that runs, but renames it: it goes on until it is
    /// closed, and the next start is the new one.
    fn new(path: PathBuf, new: Staged) -> io::Result<Replaced> {
        let mut old = path.as_os_str().to_owned();
        old.push(format!(".{}{OLD}", std::process::id()));
        let old = PathBuf::from(old);
        let old = match fs::rename(&path, &old) {
            Ok(()) => Some(old),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        let replaced = Replaced { path, old };
        new.commit().inspect_err(|_| replaced.undo())?;
        Ok(replaced)
    }

    /// Leaves what was there.
    fn undo(&self) {
        let _ = match &self.old {
            Some(old) => fs::rename(old, &self.path),
            None => fs::remove_file(&self.path),
        };
    }
}

/// Whether `text` is a number.
fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `text` is two numbers with a `-` between them.
fn is_pair(text: &str) -> bool {
    text.split_once('-')
        .is_some_and(|(a, b)| is_number(a) && is_number(b))
}

/// The files of `folder` called `start`, something that `is_ours` and `end`.
fn between(folder: &Path, start: &str, is_ours: fn(&str) -> bool, end: &str) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let ours = |entry: &fs::DirEntry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let middle = name.strip_prefix(start).and_then(|n| n.strip_suffix(end));
        middle.is_some_and(is_ours)
    };
    entries.filter(ours).map(|entry| entry.path()).collect()
}

/// What replaced copies of the program `name` of `folder` there are: they were running then.
pub(crate) fn replaced_copies(folder: &Path, name: &str) -> Vec<PathBuf> {
    between(folder, &format!("{name}."), is_number, OLD)
}

/// Removes what earlier installs left of the file `name` in `folder`. A copy that still runs
/// stays.
pub(crate) fn sweep(folder: &Path, name: &str) {
    let cut = between(folder, &format!("{name}{TMP_MARK}"), is_pair, "");
    for left in replaced_copies(folder, name).into_iter().chain(cut) {
        let _ = fs::remove_file(left);
    }
}

/// How the uninstaller is called once it is out of its folder.
const AWAY: (&str, &str) = ("dolfterm-uninstall-", ".exe");

/// Moves `program`, which runs, to the first of `folders` that takes it: it cannot be removed, but
/// where it is it would keep its folder.
pub(crate) fn move_away(program: &Path, folders: &[&Path]) -> io::Result<()> {
    let name = format!("{}{}{}", AWAY.0, std::process::id(), AWAY.1);
    let mut moved = Err(io::ErrorKind::NotFound.into());
    for folder in folders {
        moved = fs::rename(program, folder.join(&name));
        if moved.is_ok() {
            break;
        }
    }
    moved
}

/// Removes the uninstallers that [`move_away`] left in `folders`.
pub(crate) fn sweep_away(folders: &[&Path]) {
    let left = folders
        .iter()
        .flat_map(|dir| between(dir, AWAY.0, is_number, AWAY.1));
    left.for_each(|path| drop(fs::remove_file(path)));
}

/// Whether the program in `path` runs now: Windows then refuses to open it for writing.
pub(crate) fn is_running(path: &Path) -> bool {
    let opened = OpenOptions::new().write(true).open(path);
    opened.is_err_and(|err| is_in_use(&err))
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

/// Whether both are the same file, however each is written.
pub(crate) fn is_same(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
pub(crate) mod tests;
