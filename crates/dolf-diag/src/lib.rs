//! Tracing initialization, rotating logs and panic hook.

use std::path::Path;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{InitError, Rotation};
use tracing_subscriber::EnvFilter;

/// Errors raised while setting up logging.
#[derive(Debug, thiserror::Error)]
pub enum DiagError {
    /// The log directory could not be created.
    #[error("cannot create log directory: {0}")]
    CreateDir(#[source] std::io::Error),
    /// The rolling file appender could not be built.
    #[error("cannot create log appender: {0}")]
    Appender(#[source] InitError),
    /// The filter directive is invalid.
    #[error("invalid log filter: {0}")]
    Filter(#[source] tracing_subscriber::filter::ParseError),
    /// A global subscriber is already installed.
    #[error("a global tracing subscriber is already installed")]
    AlreadyInitialized,
}

/// Keeps the background log writer alive; dropping it flushes pending records.
#[derive(Debug)]
pub struct LogGuard {
    _guard: WorkerGuard,
}

/// Installs the global subscriber writing daily-rolled files (`dolfterm.<date>.log`, 7 kept)
/// into `log_dir`. The filter comes from `DOLFTERM_LOG`, falling back to `default_filter`.
///
/// # Errors
/// Fails if the directory or appender cannot be created, the filter is invalid, or a
/// global subscriber is already installed.
pub fn init(log_dir: &Path, default_filter: &str) -> Result<LogGuard, DiagError> {
    std::fs::create_dir_all(log_dir).map_err(DiagError::CreateDir)?;
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix("dolfterm")
        .filename_suffix("log")
        .max_log_files(7)
        .build(log_dir)
        .map_err(DiagError::Appender)?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = match std::env::var("DOLFTERM_LOG") {
        Ok(v) if !v.is_empty() => EnvFilter::try_new(v),
        _ => EnvFilter::try_new(default_filter),
    }
    .map_err(DiagError::Filter)?;
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .try_init()
        .map_err(|_| DiagError::AlreadyInitialized)?;
    Ok(LogGuard { _guard: guard })
}

/// Logs panics (thread, location and a `&str`/`String` payload message) via `tracing`,
/// then runs the previously installed hook.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let location = info
            .location()
            .map_or_else(String::new, ToString::to_string);
        // Only the payload length is logged: panic messages may embed runtime data (ARCHITECTURE.md 4.5).
        let payload = info.payload();
        let payload_len = payload
            .downcast_ref::<&str>()
            .map(|s| s.len())
            .or_else(|| payload.downcast_ref::<String>().map(String::len))
            .unwrap_or(0);
        tracing::error!(
            thread = thread.name().unwrap_or("<unnamed>"),
            location,
            payload_len,
            "panic"
        );
        previous(info);
    }));
}
