//! Bytes of a 10 MiB file shown with `type`, per second, through a `Session` and through a raw
//! drain-only `Pty` (the `ConPTY` ceiling); the session overhead is the relative difference.

use std::fs::File;
use std::io::Read;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use dolf_conpty::{Pty, PtySize, SpawnRequest};
use dolf_session::{Session, SessionEvent, SessionId};

use crate::{Report, cmd_exe, session_spec};

const FILE_BYTES: usize = 10 << 20;
/// Each variant runs this many times; the fastest run is kept (least disturbed). With 2, the
/// overhead of the same code went from -11 to 16 % in a busy computer.
const ROUNDS: usize = 4;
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

/// Seconds for `cmd /c type <path>` to finish through a `Session` (until `Exited`).
fn session_seconds(path_arg: &str) -> Result<f64> {
    let spec = session_spec(&["/c", "type", path_arg])?;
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
    Ok(elapsed.as_secs_f64())
}

/// Seconds for the same command on a bare `Pty` whose output is only drained (no terminal).
fn raw_seconds(path_arg: &str) -> Result<f64> {
    let req = SpawnRequest {
        program: cmd_exe()?,
        args: vec!["/c".into(), "type".into(), path_arg.into()],
        cwd: None,
        env: Vec::new(),
        size: PtySize::new(120, 30)?,
    };
    let start = Instant::now();
    let (mut pty, mut reader, writer) = Pty::spawn(&req)?;
    let process = pty.process()?;
    let drain = std::thread::spawn(move || {
        let mut buf = vec![0u8; 65_536];
        while reader.read(&mut buf).is_ok_and(|n| n > 0) {}
    });
    if process.wait(Some(TIMEOUT))?.is_none() {
        bail!("`type` did not finish within {TIMEOUT:?}");
    }
    pty.close_console();
    drop(writer);
    let _ = drain.join();
    Ok(start.elapsed().as_secs_f64())
}

pub(crate) fn run() -> Result<Report> {
    let path = std::env::temp_dir().join(format!("dolf-bench-{}.txt", std::process::id()));
    let _guard = TempFile(&path);
    let bytes = write_file(&path)?;
    let path_arg = path.to_string_lossy().into_owned();
    let mut raw = f64::INFINITY;
    let mut session = f64::INFINITY;
    for _ in 0..ROUNDS {
        raw = raw.min(raw_seconds(&path_arg)?);
        session = session.min(session_seconds(&path_arg)?);
    }
    #[allow(clippy::cast_precision_loss)]
    let mb = bytes as f64 / 1e6;
    let (raw_mb_s, session_mb_s) = (mb / raw, mb / session);
    eprintln!(
        "throughput: {bytes} bytes; raw {raw:.2}s ({raw_mb_s:.2} MB/s), session {session:.2}s ({session_mb_s:.2} MB/s)"
    );
    Ok(Report::from([
        ("pty_throughput_mb_s".to_string(), session_mb_s),
        (
            "session_overhead_pct".to_string(),
            (raw_mb_s / session_mb_s - 1.0) * 100.0,
        ),
    ]))
}
