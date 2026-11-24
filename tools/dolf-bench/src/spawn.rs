//! Time from `Pty::spawn` to the first byte read from the pseudoconsole.

use std::io::Read;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use dolf_conpty::{Pty, PtySize, SpawnRequest};

use crate::{Report, cmd_exe};

const WARMUP: usize = 3;
const RUNS: usize = 20;

fn once() -> Result<f64> {
    let req = SpawnRequest {
        program: cmd_exe()?,
        args: vec!["/c".into(), "echo".into(), "x".into()],
        cwd: None,
        env: Vec::new(),
        size: PtySize::new(120, 30)?,
    };
    let start = Instant::now();
    let (mut pty, mut reader, writer) = Pty::spawn(&req)?;
    let mut byte = [0u8; 1];
    reader
        .read(&mut byte)
        .context("cannot read the first byte")?;
    let elapsed = start.elapsed();
    // Let the child finish, then close the console; keep draining so the close cannot block.
    let process = pty.process()?;
    let drain = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while reader.read(&mut buf).is_ok_and(|n| n > 0) {}
    });
    process.wait(Some(Duration::from_secs(5)))?;
    pty.close_console();
    drop(writer);
    let _ = drain.join();
    Ok(elapsed.as_secs_f64() * 1e3)
}

pub(crate) fn run() -> Result<Report> {
    for _ in 0..WARMUP {
        once()?;
    }
    let mut samples = (0..RUNS).map(|_| once()).collect::<Result<Vec<_>>>()?;
    samples.sort_by(f64::total_cmp);
    // Nearest-rank 95th percentile.
    let rank = (RUNS * 95).div_ceil(100) - 1;
    eprintln!("spawn samples (ms): {samples:.1?}");
    Ok(Report::from([(
        "spawn_first_byte_p95_ms".to_string(),
        samples[rank],
    )]))
}
