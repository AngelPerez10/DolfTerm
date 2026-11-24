//! Tracing initialization, rotating logs and panic hook.
#![forbid(unsafe_code)]

use std::path::Path;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{InitError, Rotation};
use tracing_subscriber::filter::{EnvFilter, FilterExt, filter_fn};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{Layer, fmt};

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
/// into `log_dir`.
///
/// The filter is `filter_override` (the binary passes `DOLFTERM_LOG`) when it is a valid
/// directive, otherwise `default_filter`. Independently of the filter, only events whose target
/// starts with `dolf` are written, so third-party crates (which may log raw terminal bytes)
/// can never reach the log file.
///
/// # Errors
/// Fails if the directory or appender cannot be created, `default_filter` is invalid, or a
/// global subscriber is already installed.
pub fn init(
    log_dir: &Path,
    default_filter: &str,
    filter_override: Option<&str>,
) -> Result<LogGuard, DiagError> {
    std::fs::create_dir_all(log_dir).map_err(DiagError::CreateDir)?;
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix("dolfterm")
        .filename_suffix("log")
        .max_log_files(7)
        .build(log_dir)
        .map_err(DiagError::Appender)?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = filter_override
        .filter(|v| !v.is_empty())
        .and_then(|v| EnvFilter::try_new(v).ok())
        .map_or_else(|| EnvFilter::try_new(default_filter), Ok)
        .map_err(DiagError::Filter)?;
    let own_targets_only = filter_fn(|meta| meta.target().starts_with("dolf"));
    let layer = fmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_filter(filter.and(own_targets_only));
    tracing_subscriber::registry()
        .with(layer)
        .try_init()
        .map_err(|_| DiagError::AlreadyInitialized)?;
    Ok(LogGuard { _guard: guard })
}

/// Logs panics via `tracing` (thread name, location and the LENGTH of a `&str`/`String`
/// payload; the payload text itself is never logged, since it may embed runtime data), then
/// runs the previously installed hook.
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
