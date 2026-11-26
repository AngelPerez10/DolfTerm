//! Bounded reads and atomic writes for small per-user files.

use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Reads a UTF-8 file of at most `max_bytes` bytes.
///
/// Returns `Ok(None)` when the file does not exist and an `InvalidData` error when it is larger
/// than `max_bytes` or is not valid UTF-8. At most `max_bytes + 1` bytes are ever read.
///
/// # Errors
/// Any I/O error other than "not found", plus `InvalidData` as described above.
pub fn read_bounded(path: &Path, max_bytes: u64) -> io::Result<Option<String>> {
    let file = match std::fs::File::open(path) {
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

/// Writes `contents` to `path` atomically: a sibling `<name>.tmp-<pid>` file is written and
/// synced, then renamed over the destination. The parent folder is created when missing and the
/// temporary file is removed if anything fails.
///
/// # Errors
/// Any I/O error from creating the folder, writing, syncing or renaming.
pub fn write_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(parent)?;
    let mut tmp_name = name.to_os_string();
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    tmp_name.push(format!(".tmp-{}-{n}", std::process::id()));
    let tmp = parent.join(tmp_name);
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(contents)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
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
