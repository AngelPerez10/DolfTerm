//! Private memory of idle sessions and of a full 10 000-line scrollback.

use std::time::Duration;

use anyhow::Result;
use dolf_term::{GridSize, Terminal, TerminalConfig};

use crate::{Report, private_mib, spawn_session};

const SETTLE: Duration = Duration::from_secs(2);
const SHELL: [&str; 2] = ["/q", "/k"];

fn scrollback_mib() -> Result<f64> {
    let before = private_mib()?;
    let config = TerminalConfig {
        scrollback_lines: 10_000,
        ..TerminalConfig::default()
    };
    let mut term = Terminal::new(GridSize::new(120, 40), &config);
    let line = format!("{}\r\n", "x".repeat(120));
    for _ in 0..10_040 {
        term.advance(line.as_bytes());
    }
    let after = private_mib()?;
    drop(term);
    Ok(after - before)
}

pub(crate) fn run() -> Result<Report> {
    let mut sessions = vec![spawn_session(1, &SHELL)?];
    std::thread::sleep(SETTLE);
    let one = private_mib()?;
    for id in 2..=5 {
        sessions.push(spawn_session(id, &SHELL)?);
    }
    std::thread::sleep(SETTLE);
    let five = private_mib()?;
    for (session, _rx) in sessions {
        let _ = session.close();
    }
    std::thread::sleep(SETTLE);
    let scrollback = scrollback_mib()?;
    eprintln!("memory: one={one:.2} five={five:.2} scrollback={scrollback:.2} MiB");
    Ok(Report::from([
        ("idle_one_session_private_mib".to_string(), one),
        ("per_session_private_mib".to_string(), (five - one) / 4.0),
        ("scrollback_10k_120_mib".to_string(), scrollback),
    ]))
}
