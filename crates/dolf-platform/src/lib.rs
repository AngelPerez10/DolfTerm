//! Shell discovery, safe executable resolution, Windows argument quoting, user paths, process metrics and process hardening.
//!
//! The test-only helpers that drive another process's window live in the separate
//! `dolf-uiprobe` crate (security rule S4).

// unsafe is permitted in this crate only; see ARCHITECTURE.md section 9.
#![allow(unsafe_code)]

pub mod clipboard;
pub mod command;
pub mod console;
pub mod drives;
mod expand;
pub mod fsutil;
pub mod git;
mod harden;
pub mod job;
pub mod links;
pub mod metrics;
pub mod os;
pub mod paths;
pub mod process;
pub mod shells;
pub mod system;
pub mod time;

pub use command::{
    CommandError, absolute_path_dirs, build_command_line, is_on_path, quote_arg, resolve_executable,
};
pub use harden::{harden_gui_process, harden_process};
pub use metrics::{
    ProcessMetrics, cpu_ms_between, current_process_age, current_process_metrics, process_metrics,
    qpc_frequency, qpc_ticks,
};
pub use shells::{ShellKind, ShellProfile, default_shell, discover_shells};
pub use system::{Hive, RealSystem, SystemView};

/// Errors raised by platform calls.
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    /// A Win32 call failed; `code` is the `GetLastError` value (or the returned status).
    #[error("{call} failed with Win32 error {code}")]
    Win32 {
        /// Name of the failing API.
        call: &'static str,
        /// Error code reported by the system.
        code: u32,
    },
    /// The host OS is older than the minimum supported Windows 11 build.
    #[error("unsupported Windows build {build}")]
    UnsupportedOs {
        /// Build number of the running system.
        build: u32,
    },
    /// A window message was not sent because the window does not belong to the named process.
    #[error("window {hwnd:#x} does not belong to process {owner_pid}")]
    WindowNotOwned {
        /// The window handle that was refused.
        hwnd: isize,
        /// The process the caller expected to own it.
        owner_pid: u32,
    },
}
