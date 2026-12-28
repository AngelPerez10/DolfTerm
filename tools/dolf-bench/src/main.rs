//! `dolf-bench`: system benchmarks that print one flat JSON object of metrics on stdout
//! (diagnostics go to stderr). Consumed by `cargo xtask bench`.
#![forbid(unsafe_code)]

mod idle;
mod leak;
mod memory;
mod spawn;
mod throughput;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use dolf_platform::{current_process_metrics, harden_process, os};
use dolf_session::{Program, Session, SessionEvent, SessionId, SessionSpec};
use dolf_term::{GridSize, TerminalConfig};

const EXIT_USAGE: u8 = 2;
const EXIT_UNSUPPORTED_OS: u8 = 3;
/// Quiet time between benchmarks so one does not disturb the process-wide metrics of the next.
const SETTLE: Duration = Duration::from_secs(1);
const MIB: f64 = 1_048_576.0;

/// Metric name to value, serialised as a flat JSON object.
type Report = BTreeMap<String, f64>;

/// Absolute path of `cmd.exe`.
fn cmd_exe() -> Result<PathBuf> {
    let root = std::env::var_os("SystemRoot").context("SystemRoot is not set")?;
    Ok(PathBuf::from(root).join("System32").join("cmd.exe"))
}

fn session_spec(args: &[&str]) -> Result<SessionSpec> {
    Ok(SessionSpec {
        program: Program {
            path: cmd_exe()?,
            args: args.iter().map(OsString::from).collect(),
        },
        then: None,
        cwd: None,
        size: GridSize::new(120, 30),
        terminal: TerminalConfig::default(),
    })
}

fn spawn_session(id: u64, args: &[&str]) -> Result<(Session, Receiver<SessionEvent>)> {
    let (tx, rx) = mpsc::channel();
    let session =
        Session::spawn(SessionId(id), session_spec(args)?, tx).context("cannot start a session")?;
    Ok((session, rx))
}

fn private_mib() -> Result<f64> {
    let m = current_process_metrics().context("cannot read process metrics")?;
    #[allow(clippy::cast_precision_loss)]
    Ok(m.private_bytes as f64 / MIB)
}

fn run_one(name: &str) -> Result<Report> {
    match name {
        "spawn" => spawn::run(),
        "throughput" => throughput::run(),
        "memory" => memory::run(),
        "idle" => idle::run(),
        "leak" => leak::run(),
        other => bail!("unknown benchmark `{other}`"),
    }
}

fn run(name: &str) -> Result<Report> {
    if name != "all" {
        return run_one(name);
    }
    let mut report = Report::new();
    for each in ["spawn", "throughput", "memory", "idle", "leak"] {
        eprintln!("dolf-bench: running {each}");
        report.extend(run_one(each)?);
        std::thread::sleep(SETTLE);
    }
    Ok(report)
}

fn main() -> ExitCode {
    if let Err(e) = harden_process() {
        eprintln!("warning: process hardening failed: {e}");
    }
    if os::check_supported_os().is_err() {
        eprintln!(
            "DolfTerm requires Windows 11 22H2 (build 22621) or later; this system is build {}.",
            os::windows_build()
        );
        return ExitCode::from(EXIT_UNSUPPORTED_OS);
    }
    let mut args = std::env::args().skip(1);
    let (Some(name), None) = (args.next(), args.next()) else {
        eprintln!("usage: dolf-bench <spawn|throughput|memory|idle|leak|all>");
        return ExitCode::from(EXIT_USAGE);
    };
    match run(&name).and_then(|r| serde_json::to_string(&r).map_err(Into::into)) {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}
