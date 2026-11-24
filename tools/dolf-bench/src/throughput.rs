//! Bytes of a 50 MiB file shown with `type` through a `Session`, per second until `Exited`.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use dolf_session::{Session, SessionEvent, SessionId};

use crate::{Report, session_spec};

const FILE_BYTES: usize = 50 << 20;
const TIMEOUT: Duration = Duration::from_secs(120);
/// One line of printable characters plus `\r\n`.
const LINE: &str =
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_=+[]{};:,.<>?/~|\r\n";

/// Deletes the file on drop.
struct TempFile<'a>(&'a Path);

impl Drop for TempFile<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

fn write_file(path: &Path) -> Result<usize> {
    let mut out = BufWriter::new(File::create(path)?);
    let mut written = 0;
    while written + LINE.len() <= FILE_BYTES {
        out.write_all(LINE.as_bytes())?;
        written += LINE.len();
    }
    out.flush()?;
    Ok(written)
}

pub(crate) fn run() -> Result<Report> {
    let path = std::env::temp_dir().join(format!("dolf-bench-{}.txt", std::process::id()));
    let _guard = TempFile(&path);
    let bytes = write_file(&path)?;
    let path_arg = path.to_string_lossy().into_owned();
    let spec = session_spec(&["/c", "type", &path_arg])?;
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    let session = Session::spawn(SessionId(1), spec, tx)?;
    loop {
        let left = TIMEOUT.saturating_sub(start.elapsed());
        match rx.recv_timeout(left) {
            Ok(SessionEvent::Exited(..)) => break,
            Ok(_) => {}
            Err(_) => bail!("`type` did not finish within {TIMEOUT:?}"),
        }
    }
    let elapsed = start.elapsed();
    let _ = session.close();
    #[allow(clippy::cast_precision_loss)]
    let mb_s = bytes as f64 / 1e6 / elapsed.as_secs_f64();
    eprintln!("throughput: {bytes} bytes in {elapsed:.2?}");
    Ok(Report::from([("pty_throughput_mb_s".to_string(), mb_s)]))
}
