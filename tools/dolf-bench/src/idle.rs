//! CPU time the process burns with four idle sessions (§1.3: zero idle work).

use std::time::Duration;

use anyhow::{Context, Result};
use dolf_platform::current_process_metrics;

use crate::{Report, spawn_session};

const SETTLE: Duration = Duration::from_secs(1);
const WINDOW: Duration = Duration::from_secs(10);

pub(crate) fn run() -> Result<Report> {
    let sessions = (1..=4)
        .map(|id| spawn_session(id, &["/q", "/k"]))
        .collect::<Result<Vec<_>>>()?;
    std::thread::sleep(SETTLE);
    let before = current_process_metrics().context("cannot read process metrics")?;
    std::thread::sleep(WINDOW);
    let after = current_process_metrics().context("cannot read process metrics")?;
    for (session, _rx) in sessions {
        let _ = session.close();
    }
    let ms = after.cpu_time.saturating_sub(before.cpu_time).as_secs_f64() * 1e3;
    Ok(Report::from([(
        "idle_cpu_ms_10s_4_sessions".to_string(),
        ms,
    )]))
}
