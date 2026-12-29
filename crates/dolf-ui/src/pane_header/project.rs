//! What a header says of the project of its pane.

use std::fmt;

use dolf_render::{Color, LogoId};

use crate::chrome::theme::{ADDED_LINES, CHANGED_FILES, REMOVED_LINES};

/// The project of the folder of a pane.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ProjectView {
    /// The folder, with `\\` between names.
    pub folder: String,
    pub language: Option<LogoId>,
    pub branch: Option<String>,
    pub changes: Option<ChangesView>,
}

/// Without the folder or the branch (D24).
impl fmt::Debug for ProjectView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProjectView")
            .field("language", &self.language)
            .field("branch", &self.branch.is_some())
            .field("changes", &self.changes)
            .finish_non_exhaustive()
    }
}

/// What changed since the last commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangesView {
    pub files: u32,
    /// Added and removed; `None` if there was too much to compare, and then there may be more
    /// files too.
    pub lines: Option<(u32, u32)>,
}

impl ChangesView {
    /// The numbers that are not zero, with their colours; nothing if nothing changed.
    pub(super) fn parts(self) -> Vec<(String, Color)> {
        let (added, removed) = self.lines.unwrap_or_default();
        let more = if self.lines.is_none() { "…" } else { "" };
        // «±0…» would read as nothing.
        let count = match self.files {
            0 => String::new(),
            files => files.to_string(),
        };
        let files = (self.files > 0 || self.lines.is_none())
            .then(|| (format!("±{count}{more}"), CHANGED_FILES));
        let added = (added > 0).then(|| (format!("+{added}"), ADDED_LINES));
        let removed = (removed > 0).then(|| (format!("−{removed}"), REMOVED_LINES));
        [files, added, removed].into_iter().flatten().collect()
    }
}
