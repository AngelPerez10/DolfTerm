//! What the header of a project says of a folder: its repository, its branch, what changed since
//! the last commit and its language.
//!
//! [`read`] only reads. The folder may be a hostile repository, so no program of its settings is
//! ever run (filters, hooks, `core.fsmonitor`), nothing leads to the network and nothing grows
//! without a limit (security rule S29).
#![forbid(unsafe_code)]

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use dolf_platform::git::{branch_of, is_on_drive};
use dolf_platform::links;

use crate::error::Error;

mod attributes;
mod budget;
mod changes;
mod checkout;
mod compare;
mod config;
mod content;
mod error;
mod files;
mod folders;
mod index;
mod language;
mod lines;
mod mode;
mod objects;
mod reader;
mod renames;
mod repo;
#[cfg(test)]
mod stored;
mod text;
mod tree;
mod user;

pub use user::UserFiles;

/// What is known of the project of a folder.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Project {
    /// The folder of the repository.
    pub root: Option<PathBuf>,
    /// The branch, or the start of the commit if there is none.
    pub branch: Option<String>,
    /// `None` if there is no repository, or it is one that cannot be read.
    pub changes: Option<Changes>,
    pub language: Option<Language>,
}

/// Without the path or the branch (D24).
impl std::fmt::Debug for Project {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Project")
            .field("root", &self.root.is_some())
            .field("branch", &self.branch.is_some())
            .field("changes", &self.changes)
            .field("language", &self.language)
            .finish()
    }
}

/// What `git diff --shortstat HEAD` says: the tracked files, staged or not, against the last
/// commit. Before the first one, against nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Files that changed. If the reading is partial, those that surely did: there may be more,
    /// and one that was renamed may count twice.
    pub files: u32,
    /// `None` if the reading is partial: there was too much to compare, or something could not
    /// be known.
    pub lines: Option<Lines>,
}

impl Changes {
    /// Whether not everything was compared.
    #[must_use]
    pub fn is_partial(&self) -> bool {
        self.lines.is_none()
    }
}

/// Lines of the text files. Those of a binary file do not count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    pub added: u32,
    pub removed: u32,
}

/// The language of a project, by the file that describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    /// `Cargo.toml`.
    Rust,
    /// `go.mod`.
    Go,
    /// `pyproject.toml` or `requirements.txt`.
    Python,
    /// `tsconfig.json`.
    TypeScript,
    /// `package.json`.
    JavaScript,
}

/// How much a reading may do. Past any of them, [`Changes`] is partial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Files that changed.
    pub files: u32,
    /// Bytes of both sides of those files.
    pub bytes: u64,
    pub time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            files: 1_000,
            bytes: 16 * 1024 * 1024,
            time: Duration::from_secs(2),
        }
    }
}

/// Reads what is known of the project of `dir`, an absolute folder of a drive; of any other,
/// nothing. It may be behind a link, but only if that leads to a drive of this computer. `None`
/// if `stop` was set meanwhile.
///
/// It blocks on the disk for up to [`Limits::time`], so it is for a worker thread.
#[must_use]
pub fn read(dir: &Path, user: &UserFiles, limits: &Limits, stop: &AtomicBool) -> Option<Project> {
    let budget = budget::Budget::new(limits, stop);
    budget.check().or_else(still_wanted).ok()?;
    // Without `..`, whose parent would not be the one of the path.
    let dir = match std::path::absolute(dir) {
        Ok(absolute)
            if dir.is_absolute()
                && is_on_drive(&absolute)
                && links::resolve(&absolute).is_some() =>
        {
            absolute
        }
        _ => return Some(Project::default()),
    };
    let root = repo::root_of(&dir);
    let mut project = Project {
        root: root.map(Path::to_path_buf),
        branch: root.and_then(branch_of),
        changes: None,
        language: language::language_of(&dir, root),
    };
    if let Some(root) = root {
        // `gix-pack` may still panic with a damaged pack: that is one more that cannot be read.
        let read = || changes::read(root, user, limits, &budget);
        let changes = catch_unwind(AssertUnwindSafe(read)).unwrap_or(Err(Error::Damaged));
        match changes {
            Ok(changes) => project.changes = Some(changes),
            Err(e) => {
                still_wanted(e).ok()?;
                tracing::debug!(reason = %e, "the changes of a project could not be read");
            }
        }
    }
    Some(project)
}

/// An error, only if it is that nobody waits for the result.
fn still_wanted(error: Error) -> Result<(), Error> {
    match error {
        Error::Cancelled => Err(error),
        _ => Ok(()),
    }
}
