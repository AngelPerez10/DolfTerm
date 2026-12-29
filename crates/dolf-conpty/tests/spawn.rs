//! End-to-end tests: real `cmd.exe` processes running inside a pseudoconsole.

// Helpers outside `#[test]` functions are not covered by `allow-unwrap-in-tests`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dolf_conpty::{Pty, PtyError, PtyReader, PtySize, SpawnRequest};

const TIMEOUT: Duration = Duration::from_secs(10);

fn cmd() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot is set"))
        .join(r"System32\cmd.exe")
}

fn req(program: PathBuf, args: &[&str], cols: u16, rows: u16) -> SpawnRequest {
    SpawnRequest {
        program,
        args: args.iter().map(OsString::from).collect(),
        cwd: None,
        env: Vec::new(),
        size: PtySize::new(cols, rows).unwrap(),
    }
}

/// Drains a `PtyReader` on a background thread until EOF.
struct Collector {
    buf: Arc<Mutex<Vec<u8>>>,
    done: Receiver<()>,
    handle: JoinHandle<()>,
}

impl Collector {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.buf.lock().unwrap()).into_owned()
    }

    /// Waits (bounded) for the reader thread to hit EOF, which happens after `close_console`.
    fn finish(self) -> String {
        self.done
            .recv_timeout(TIMEOUT)
            .expect("reader thread did not reach EOF after close_console");
        self.handle.join().unwrap();
        String::from_utf8_lossy(&self.buf.lock().unwrap()).into_owned()
    }
}

fn spawn_collector(mut reader: PtyReader) -> Collector {
    let buf = Arc::new(Mutex::new(Vec::new()));
    let (tx, done) = mpsc::channel();
    let sink = Arc::clone(&buf);
    let handle = thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => sink.lock().unwrap().extend_from_slice(&chunk[..n]),
            }
        }
        let _ = tx.send(());
    });
    Collector { buf, done, handle }
}

fn wait_until(collected: &Collector, pred: impl Fn(&str) -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred(&collected.text()) {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    pred(&collected.text())
}

/// Spawns `req`, waits (bounded) for the process to exit, closes the console and returns the output.
fn run_to_exit(req: &SpawnRequest) -> String {
    let (mut pty, reader, writer) = Pty::spawn(req).unwrap();
    let collected = spawn_collector(reader);
    let exit = pty.process().unwrap().wait(Some(TIMEOUT)).unwrap();
    pty.close_console();
    let out = collected.finish();
    drop(writer);
    assert!(
        exit.is_some(),
        "process did not exit in time; output: {out:?}"
    );
    out
}

#[test]
fn echo_output_is_read() {
    let out = run_to_exit(&req(cmd(), &["/c", "echo dolf-marker"], 120, 30));
    assert!(out.contains("dolf-marker"), "{out:?}");
}

// Review Focus #2: cargo test runs with redirected stdio; if the child inherited it, the marker
// would go to the test harness instead of the PTY and this assertion would fail.
const INNER_MARKER: &str = "DOLF_CONPTY_REDIRECTED_INNER";
const INNER_TEST: &str = "child_output_goes_through_pty_inner";

// The outer test re-launches this test binary with piped stdio, so the inner test is guaranteed
// to run with redirected stdin/stdout/stderr regardless of how `cargo test` itself was started.
#[test]
fn child_output_goes_through_pty_when_parent_stdio_redirected() {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", INNER_TEST, "--ignored", "--nocapture"])
        .env(INNER_MARKER, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out_reader = thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let err_reader = thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            break None;
        }
        thread::sleep(Duration::from_millis(50));
    };
    let out = out_reader.join().unwrap();
    let err = err_reader.join().unwrap();
    let status = status.expect("inner test timed out");
    assert!(
        status.success(),
        "inner test failed:
{out}
{err}"
    );
    // A filter that matched nothing also exits successfully; require that the test really ran.
    assert!(
        out.contains("1 passed"),
        "inner test did not run:
{out}
{err}"
    );
}

/// Run only by the test above, with redirected stdio.
#[test]
#[ignore = "launched by child_output_goes_through_pty_when_parent_stdio_redirected"]
fn child_output_goes_through_pty_inner() {
    if std::env::var_os(INNER_MARKER).is_none() {
        eprintln!("SKIP: {INNER_MARKER} is not set; this test only runs from its outer test");
        return;
    }
    let out = run_to_exit(&req(cmd(), &["/c", "echo redirected-ok"], 120, 30));
    assert!(out.contains("redirected-ok"), "{out:?}");
}

#[test]
fn exit_code_is_reported() {
    let (mut pty, reader, _writer) = Pty::spawn(&req(cmd(), &["/c", "exit 7"], 80, 24)).unwrap();
    let collected = spawn_collector(reader);
    let exit = pty.process().unwrap().wait(Some(TIMEOUT)).unwrap();
    pty.close_console();
    collected.finish();
    assert_eq!(exit, Some(7));
}

#[test]
fn wait_times_out_while_process_runs() {
    let (mut pty, reader, mut writer) = Pty::spawn(&req(cmd(), &["/q", "/k"], 80, 24)).unwrap();
    let collected = spawn_collector(reader);
    let process = pty.process().unwrap();
    assert_eq!(process.wait(Some(Duration::from_millis(50))).unwrap(), None);
    writer.write_all(b"exit\r\n").unwrap();
    assert_eq!(process.wait(Some(TIMEOUT)).unwrap(), Some(0));
    pty.close_console();
    collected.finish();
}

#[test]
fn written_input_reaches_child() {
    let (mut pty, reader, mut writer) = Pty::spawn(&req(cmd(), &["/q", "/k"], 120, 30)).unwrap();
    let collected = spawn_collector(reader);
    writer.write_all(b"set /a 40+2\r\n").unwrap(); // typed text never contains "42"
    assert!(
        wait_until(&collected, |s| s.contains("42"), TIMEOUT),
        "{:?}",
        collected.text()
    );
    writer.write_all(b"exit\r\n").unwrap();
    assert!(
        pty.process()
            .unwrap()
            .wait(Some(TIMEOUT))
            .unwrap()
            .is_some(),
        "process did not exit in time"
    );
    pty.close_console();
    collected.finish();
}

#[test]
fn resize_is_visible_to_child() {
    let (mut pty, reader, mut writer) = Pty::spawn(&req(cmd(), &["/q", "/k"], 100, 30)).unwrap();
    let collected = spawn_collector(reader);
    pty.resize(PtySize::new(133, 40).unwrap()).unwrap();
    writer.write_all(b"mode con\r\n").unwrap();
    assert!(
        wait_until(&collected, |s| s.contains("133"), TIMEOUT),
        "{:?}",
        collected.text()
    );
    writer.write_all(b"exit\r\n").unwrap();
    assert!(
        pty.process()
            .unwrap()
            .wait(Some(TIMEOUT))
            .unwrap()
            .is_some(),
        "process did not exit in time"
    );
    pty.close_console();
    collected.finish();
}

#[test]
fn cwd_and_env_are_applied() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = req(cmd(), &["/c", "cd & echo %DOLF_TEST_VAR%"], 250, 30);
    r.cwd = Some(dir.path().to_path_buf());
    r.env = vec![("DOLF_TEST_VAR".into(), Some("env-ok".into()))];
    let out = run_to_exit(&r);
    assert!(out.contains("env-ok"), "{out:?}");
    assert!(
        out.to_lowercase()
            .contains(&dir.path().to_string_lossy().to_lowercase()),
        "{out:?}"
    );
}

#[test]
fn close_console_is_idempotent() {
    let (mut pty, reader, _writer) = Pty::spawn(&req(cmd(), &["/c", "exit 0"], 80, 24)).unwrap();
    let collected = spawn_collector(reader);
    assert!(
        pty.process()
            .unwrap()
            .wait(Some(TIMEOUT))
            .unwrap()
            .is_some(),
        "process did not exit in time"
    );
    pty.close_console();
    pty.close_console();
    collected.finish();
    assert!(pty.resize(PtySize::new(80, 24).unwrap()).is_err());
}

#[test]
fn pid_matches_a_live_process() {
    let (mut pty, reader, _writer) = Pty::spawn(&req(cmd(), &["/c", "exit 0"], 80, 24)).unwrap();
    let collected = spawn_collector(reader);
    assert_ne!(pty.pid(), 0);
    assert_ne!(pty.pid(), std::process::id());
    assert!(
        pty.process()
            .unwrap()
            .wait(Some(TIMEOUT))
            .unwrap()
            .is_some(),
        "process did not exit in time"
    );
    pty.close_console();
    collected.finish();
}

#[test]
fn relative_program_is_rejected() {
    assert!(matches!(
        Pty::spawn(&req("cmd.exe".into(), &[], 80, 24)),
        Err(PtyError::ProgramNotAbsolute)
    ));
}

#[test]
fn batch_program_is_rejected_by_command_validation() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("run.bat");
    std::fs::write(&script, "@echo hi\r\n").unwrap();
    assert!(matches!(
        Pty::spawn(&req(script, &[], 80, 24)),
        Err(PtyError::Command(
            dolf_platform::CommandError::UnsupportedExtension
        ))
    ));
}

#[test]
fn invalid_cwd_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = req(cmd(), &["/c", "exit 0"], 80, 24);
    r.cwd = Some(PathBuf::from("relative"));
    assert!(matches!(Pty::spawn(&r), Err(PtyError::InvalidCwd)));
    r.cwd = Some(dir.path().join("missing"));
    assert!(matches!(Pty::spawn(&r), Err(PtyError::InvalidCwd)));
}

#[test]
fn invalid_env_is_rejected() {
    let mut r = req(cmd(), &["/c", "exit 0"], 80, 24);
    r.env = vec![("A=B".into(), Some("x".into()))];
    assert!(matches!(Pty::spawn(&r), Err(PtyError::InvalidEnv)));
}

#[test]
fn zero_size_is_rejected() {
    assert!(matches!(PtySize::new(0, 24), Err(PtyError::InvalidSize)));
}
