//! Process lifecycle: exit codes, termination and bounded console shutdown.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dolf_conpty::{Pty, PtyReader, PtySize, SpawnRequest};

const TIMEOUT: Duration = Duration::from_secs(10);

fn cmd() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot is set"))
        .join(r"System32\cmd.exe")
}

fn req(args: &[&str]) -> SpawnRequest {
    SpawnRequest {
        program: cmd(),
        args: args.iter().map(OsString::from).collect(),
        cwd: None,
        env: Vec::new(),
        size: PtySize::new(80, 24).unwrap(),
    }
}

/// Drains the reader on a thread until EOF, discarding the output.
struct Drain {
    done: Receiver<()>,
    handle: JoinHandle<()>,
}

impl Drain {
    /// Waits (bounded) for EOF, which happens after `close_console`.
    fn finish(self) {
        self.done
            .recv_timeout(TIMEOUT)
            .expect("reader did not reach EOF after close_console");
        self.handle.join().unwrap();
    }
}

fn spawn_drain(mut reader: PtyReader) -> Drain {
    let (tx, done) = mpsc::channel();
    let handle = thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(n) = reader.read(&mut chunk) {
            if n == 0 {
                break;
            }
        }
        let _ = tx.send(());
    });
    Drain { done, handle }
}

#[test]
fn exit_code_is_reported() {
    let (mut pty, reader, _w) = Pty::spawn(&req(&["/c", "exit 7"])).unwrap();
    let drain = spawn_drain(reader);
    let code = pty.process().unwrap().wait(Some(TIMEOUT)).unwrap();
    pty.close_console();
    drain.finish();
    assert_eq!(code, Some(7));
}

#[test]
fn wait_times_out_then_terminate_ends_process() {
    let (mut pty, reader, _w) = Pty::spawn(&req(&["/q", "/k"])).unwrap();
    let drain = spawn_drain(reader);
    let p = pty.process().unwrap();
    assert_eq!(p.wait(Some(Duration::from_millis(200))).unwrap(), None);
    p.terminate(1).unwrap();
    let code = p.wait(Some(Duration::from_secs(5))).unwrap();
    pty.close_console();
    drain.finish();
    assert_eq!(code, Some(1));
}

#[test]
fn terminate_after_exit_is_ok() {
    let (mut pty, reader, _w) = Pty::spawn(&req(&["/c", "exit 3"])).unwrap();
    let drain = spawn_drain(reader);
    let p = pty.process().unwrap();
    assert_eq!(p.wait(Some(TIMEOUT)).unwrap(), Some(3));
    p.terminate(9).unwrap();
    // The original exit code is preserved.
    assert_eq!(p.wait(Some(TIMEOUT)).unwrap(), Some(3));
    pty.close_console();
    drain.finish();
}

// Review Focus #1: closing the console while the child floods the output pipe must not hang.
#[test]
fn close_console_completes_while_child_floods() {
    let (mut pty, mut reader, _w) =
        Pty::spawn(&req(&["/c", "for /l %i in (0,0,1) do @echo flood-line"])).unwrap();
    let drained = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&drained);
    let (tx, done) = mpsc::channel();
    let reader_thread = thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(n) = reader.read(&mut chunk) {
            if n == 0 {
                break;
            }
            counter.fetch_add(n, Ordering::Relaxed);
        }
        let _ = tx.send(());
    });
    let p = pty.process().unwrap();
    let deadline = Instant::now() + TIMEOUT;
    while drained.load(Ordering::Relaxed) == 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    thread::sleep(Duration::from_millis(300));
    assert!(
        drained.load(Ordering::Relaxed) > 0,
        "child never produced output"
    );
    assert_eq!(
        p.wait(Some(Duration::ZERO)).unwrap(),
        None,
        "flooder exited early"
    );

    // Close on its own thread so a regression fails the test instead of hanging it.
    let (done_tx, closed) = mpsc::channel();
    let close_thread = thread::spawn(move || {
        let t = Instant::now();
        pty.close_console();
        let _ = done_tx.send(t.elapsed());
        pty
    });
    let close_result = closed.recv_timeout(Duration::from_secs(5));
    let code = p.wait(Some(Duration::from_secs(5))).unwrap();
    if code.is_none() {
        p.terminate(1).unwrap(); // do not leave the flooder behind
    }
    assert!(
        close_result.is_ok(),
        "close_console did not complete within 5s"
    );
    let _pty = close_thread.join().unwrap();
    done.recv_timeout(TIMEOUT)
        .expect("reader did not reach EOF");
    reader_thread.join().unwrap();
    assert!(code.is_some(), "child survived console close");
}

#[test]
fn terminate_twice_is_ok() {
    let (mut pty, reader, _w) = Pty::spawn(&req(&["/q", "/k"])).unwrap();
    let drain = spawn_drain(reader);
    let p = pty.process().unwrap();
    p.terminate(1).unwrap();
    p.terminate(2).unwrap();
    assert_eq!(p.wait(Some(Duration::from_secs(5))).unwrap(), Some(1));
    pty.close_console();
    drain.finish();
}
