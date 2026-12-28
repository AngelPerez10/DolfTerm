//! Handle-leak check. Kept alone in its own test binary: the process-wide handle count is
//! flaky when other tests run in parallel threads.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use dolf_conpty::{Pty, PtySize, SpawnRequest};

fn cycle() {
    let program = PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot is set"))
        .join(r"System32\cmd.exe");
    let req = SpawnRequest {
        program,
        args: ["/c", "exit 0"].iter().map(OsString::from).collect(),
        cwd: None,
        env: Vec::new(),
        size: PtySize::new(80, 24).unwrap(),
    };
    let (mut pty, mut reader, _w) = Pty::spawn(&req).unwrap();
    let drain = thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(n) = reader.read(&mut chunk) {
            if n == 0 {
                break;
            }
        }
    });
    let ends = |pty: &Pty| {
        let limit = Some(Duration::from_secs(10));
        let code = pty.process().unwrap().wait(limit).unwrap();
        assert!(code.is_some(), "process did not exit in time");
    };
    ends(&pty);
    pty.relaunch(&req).unwrap();
    ends(&pty);
    pty.close_console();
    drain.join().unwrap();
}

#[test]
fn repeated_spawn_close_does_not_leak_handles() {
    for _ in 0..5 {
        cycle();
    }
    let base = dolf_platform::current_process_metrics()
        .unwrap()
        .handle_count;
    for _ in 0..50 {
        cycle();
    }
    let after = dolf_platform::current_process_metrics()
        .unwrap()
        .handle_count;
    assert!(after <= base + 10, "handles {base} -> {after}");
}
