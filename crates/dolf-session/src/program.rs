//! What a session runs.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use dolf_term::{GridSize, TerminalConfig};

/// A program and what it is given.
#[derive(Clone, PartialEq, Eq)]
pub struct Program {
    /// Absolute path of the executable.
    pub path: PathBuf,
    /// Each reaches the program as it is, whatever it holds.
    pub args: Vec<OsString>,
    /// Variables it gets, over the inherited ones and those of every session.
    pub env: Vec<(OsString, OsString)>,
}

impl Program {
    /// `path` with `args`, and no variables of its own.
    #[must_use]
    pub fn new(path: PathBuf, args: Vec<OsString>) -> Program {
        Program {
            path,
            args,
            env: Vec::new(),
        }
    }
}

impl fmt::Debug for Program {
    // An argument can be what the user asks an agent (S28).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Program")
            .field("args", &self.args.len())
            .finish_non_exhaustive()
    }
}

/// What to run in a session.
#[derive(Debug, Clone)]
pub struct SessionSpec {
    pub program: Program,
    /// What takes the console over when `program` ends on its own, with the screen and the
    /// history as they are. The session goes on, and ends with it.
    pub then: Option<Program>,
    /// Working directory of both; `None` inherits `DolfTerm`'s.
    pub cwd: Option<PathBuf>,
    pub size: GridSize,
    pub terminal: TerminalConfig,
}
