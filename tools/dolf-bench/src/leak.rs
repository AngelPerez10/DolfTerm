//! Private memory and handle growth over repeated spawn + close cycles.

use std::time::Duration;

use anyhow::{Context, Result};
use dolf_platform::current_process_metrics;

use crate::{MIB, Report, spawn_session};

const WARMUP: usize = 20;
const CYCLES: usize = 200;

fn cycle() -> Result<()> {
    let (session, _rx) = spawn_session(1, &["/c", "exit"])?;
    let _ = session.close();
    Ok(())
}

pub(crate) fn run() -> Result<Report> {
    for _ in 0..WARMUP {
        cycle()?;
    }
    std::thread::sleep(Duration::from_secs(1));
    let before = current_process_metrics().context("cannot read process metrics")?;
    for _ in 0..CYCLES {
        cycle()?;
    }
    std::thread::sleep(Duration::from_secs(1));
    let after = current_process_metrics().context("cannot read process metrics")?;
    #[allow(clippy::cast_precision_loss)]
    let private = (after.private_bytes as f64 - before.private_bytes as f64) / MIB;
    let handles = f64::from(after.handle_count) - f64::from(before.handle_count);
    eprintln!("leak: private {private:.3} MiB, handles {handles}");
    Ok(Report::from([
        ("leak_private_delta_mib".to_string(), private),
        ("leak_handle_delta".to_string(), handles),
    ]))
}
