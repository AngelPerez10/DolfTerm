//! Bounded reads and atomic writes for small per-user files.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
/// Temporary names tried after one that is taken.
const MAX_TMP_TRIES: u32 = 100;

/// Reads a UTF-8 file of at most `max_bytes` bytes.
///
/// Returns `Ok(None)` when the file does not exist and an `InvalidData` error when it is larger
/// than `max_bytes` or is not valid UTF-8. At most `max_bytes + 1` bytes are ever read.
///
/// # Errors
/// Any I/O error other than "not found", plus `InvalidData` as described above.
pub fn read_bounded(path: &Path, max_bytes: u64) -> io::Result<Option<String>> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file exceeds the size limit",
        ));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "file is not valid UTF-8"))
}

/// Between the name of a file and the numbers of a temporary one of it.
pub const TMP_MARK: &str = ".tmp-";

/// Creates `<name>.tmp-<pid>-<n>` beside `path`. It is always a new file: one that is already
/// there may be a link that someone left to have another file written over.
fn create_temporary(path: &Path) -> io::Result<(PathBuf, File)> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let mut tries = 0;
    loop {
        let mut tmp_name = name.to_os_string();
        let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        tmp_name.push(format!("{TMP_MARK}{}-{n}", std::process::id()));
        let tmp = path.with_file_name(tmp_name);
        match File::create_new(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < MAX_TMP_TRIES => {
                tries += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// The new content of a file, whole and on the disk beside it. It takes its place with
/// [`Staged::commit`], and is removed if that never comes.
#[derive(Debug)]
pub struct Staged {
    tmp: PathBuf,
    path: PathBuf,
    committed: bool,
}

impl Staged {
    /// Writes and syncs `contents`; the file in `path` does not change yet. Its folder must exist.
    ///
    /// # Errors
    /// Any I/O error from creating, writing or syncing the temporary file.
    pub fn write(path: &Path, contents: &[u8]) -> io::Result<Staged> {
        let (tmp, mut file) = create_temporary(path)?;
        // From here on it is removed if anything fails, once `file` is closed.
        let staged = Staged {
            tmp,
            path: path.to_path_buf(),
            committed: false,
        };
        let written = file.write_all(contents).and_then(|()| file.sync_all());
        drop(file);
        written.map(|()| staged)
    }

    /// Renames it over the destination.
    ///
    /// # Errors
    /// Any I/O error from renaming.
    pub fn commit(mut self) -> io::Result<()> {
        std::fs::rename(&self.tmp, &self.path)?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.tmp);
        }
    }
}

/// Writes `contents` to `path` atomically (see [`Staged`]). The parent folder is created when
/// missing.
///
/// # Errors
/// Any I/O error from creating the folder, writing, syncing or renaming.
pub fn write_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    Staged::write(path, contents)?.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;

    #[test]
    fn read_bounded_rejects_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, vec![b'a'; 65]).unwrap();
        assert_eq!(
            read_bounded(&p, 64).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        std::fs::write(&p, vec![b'a'; 64]).unwrap();
        assert_eq!(read_bounded(&p, 64).unwrap().unwrap().len(), 64);
    }

    #[test]
    fn read_bounded_rejects_non_utf8() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, [0xff, 0xfe]).unwrap();
        assert_eq!(
            read_bounded(&p, 64).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
    }

    #[test]
    fn read_bounded_missing_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            read_bounded(&dir.path().join("nope"), 64)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn write_atomic_failure_removes_the_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("occupied");
        std::fs::create_dir(&dest).unwrap();
        assert!(write_atomic(&dest, b"x").is_err());
        let leftovers = std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".tmp-")
            })
            .count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn write_atomic_never_writes_through_what_is_already_there() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("state.toml");
        let victim = dir.path().join("victim");
        std::fs::write(&victim, "precious").unwrap();
        // Whichever name comes next, it is taken by a link to the victim.
        let next = TMP_COUNTER.load(Ordering::Relaxed);
        for n in next..next + 20 {
            let planted = format!("state.toml.tmp-{}-{n}", std::process::id());
            std::fs::hard_link(&victim, dir.path().join(planted)).unwrap();
        }
        write_atomic(&dest, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "new");
    }

    #[test]
    fn write_atomic_replaces_and_leaves_no_temp() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sub").join("state.toml");
        write_atomic(&p, b"a").unwrap();
        write_atomic(&p, b"b").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "b");
        let names: Vec<_> = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["state.toml".to_owned()]);
    }
}
