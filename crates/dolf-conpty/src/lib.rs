//! Safe `ConPTY` wrapper: pseudoconsole creation, process launch, pipes, resize, exit wait and orderly close.

// unsafe is permitted in this crate only; see ARCHITECTURE.md section 9.
#![allow(unsafe_code)]

mod env;
mod process;
mod pty;
mod size;

pub use env::build_environment_block;
pub use process::ProcessHandle;
pub use pty::{Pty, PtyReader, PtyWriter, SpawnRequest};
pub use size::PtySize;

/// Errors raised while creating or driving a pseudoconsole.
#[derive(Debug, thiserror::Error)]
pub enum PtyError {
    /// Columns and rows must both be in `1..=i16::MAX`.
    #[error("pseudoconsole size out of range")]
    InvalidSize,
    /// The program path is not absolute.
    #[error("program path must be absolute")]
    ProgramNotAbsolute,
    /// The working directory is not an absolute path to an existing directory.
    #[error("working directory must be an absolute path to an existing directory")]
    InvalidCwd,
    /// An environment variable has an empty name, a `=` after its first character, or a NUL.
    #[error("invalid environment variable")]
    InvalidEnv,
    /// The program or arguments could not be turned into a safe command line.
    #[error(transparent)]
    Command(#[from] dolf_platform::CommandError),
    /// A Win32 call failed; `code` is the `GetLastError` value (or the failing `HRESULT`).
    #[error("{call} failed with Win32 error {code}")]
    Win32 {
        /// Name of the failing API.
        call: &'static str,
        /// Error code reported by the system.
        code: u32,
    },
}
