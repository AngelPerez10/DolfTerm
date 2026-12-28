//! A second program in the same pseudoconsole, once the first one ended.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use dolf_conpty::{Pty, PtyError, PtyReader, PtySize, SpawnRequest};

const TIMEOUT: Duration = Duration::from_secs(10);

fn cmd(args: &[&str]) -> SpawnRequest {
    let root = PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot is set"));
    SpawnRequest {
        program: root.join(r"System32\cmd.exe"),
        args: args.iter().map(OsString::from).collect(),
        cwd: None,
        env: Vec::new(),
        size: PtySize::new(80, 24).unwrap(),
    }
}

/// Everything the console wrote, read on a thread of its own.
struct Output {
    chunks: Receiver<Vec<u8>>,
    text: String,
}

impl Output {
    fn of(mut reader: PtyReader) -> Output {
        let (tx, chunks) = mpsc::channel();
        thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(n) = reader.read(&mut chunk) {
                if n == 0 || tx.send(chunk[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Output {
            chunks,
            text: String::new(),
        }
    }

    fn wait_for(&mut self, needle: &str) {
        let end = Instant::now() + TIMEOUT;
        while !self.text.contains(needle) {
            let left = end.saturating_duration_since(Instant::now());
            match self.chunks.recv_timeout(left) {
                Ok(chunk) => self.text.push_str(&String::from_utf8_lossy(&chunk)),
                Err(e) => panic!("no {needle:?} ({e}) in {:?}", self.text),
            }
        }
    }

    fn wait_end(&mut self) {
        loop {
            match self.chunks.recv_timeout(TIMEOUT) {
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => panic!("the output did not end"),
            }
        }
    }
}

#[test]
fn a_second_program_takes_the_console_over() {
    let (mut pty, reader, mut writer) = Pty::spawn(&cmd(&["/c", "echo first-one"])).unwrap();
    let mut output = Output::of(reader);
    let (first, first_pid) = (pty.process().unwrap(), pty.pid());
    assert_eq!(first.wait(Some(TIMEOUT)).unwrap(), Some(0));
    output.wait_for("first-one");

    pty.relaunch(&cmd(&["/q", "/k", "echo second-one"]))
        .unwrap();
    assert_ne!(pty.pid(), first_pid);
    output.wait_for("second-one");
    // It has the keyboard too.
    writer.write_all(b"echo typed-%OS%\r").unwrap();
    output.wait_for("typed-Windows_NT");
    writer.write_all(b"exit 5\r").unwrap();
    let second = pty.process().unwrap();
    assert_eq!(second.wait(Some(TIMEOUT)).unwrap(), Some(5));
    pty.close_console();
    output.wait_end();
}

#[test]
fn a_program_that_cannot_start_leaves_the_console_usable() {
    let (mut pty, reader, _writer) = Pty::spawn(&cmd(&["/c", "exit 3"])).unwrap();
    let mut output = Output::of(reader);
    assert_eq!(pty.process().unwrap().wait(Some(TIMEOUT)).unwrap(), Some(3));
    let pid = pty.pid();
    let mut missing = cmd(&[]);
    missing.program = missing.program.with_file_name("no-such-program.exe");
    assert!(matches!(
        pty.relaunch(&missing),
        Err(PtyError::Win32 {
            call: "CreateProcessW",
            ..
        })
    ));
    assert_eq!(pty.pid(), pid);
    pty.relaunch(&cmd(&["/c", "echo still-here"])).unwrap();
    output.wait_for("still-here");
    pty.close_console();
    output.wait_end();
}

#[test]
fn a_closed_console_takes_no_program() {
    let (mut pty, reader, _writer) = Pty::spawn(&cmd(&["/c", "exit 0"])).unwrap();
    let mut output = Output::of(reader);
    pty.close_console();
    output.wait_end();
    assert!(matches!(
        pty.relaunch(&cmd(&["/c", "exit 0"])),
        Err(PtyError::Win32 { .. })
    ));
}
