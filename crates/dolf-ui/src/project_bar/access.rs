//! What assistive technology sees of the project bar: one text that says it all in words.

use dolf_render::{LogoId, RectF};
use dolf_window::AccessRole;

use super::{ChangesView, ProjectView};
use crate::access::{AccessTree, Item};

impl AccessTree {
    /// Adds the bar drawn in `r`.
    pub fn add_project_bar(&mut self, r: RectF, view: &ProjectView) {
        let name = view.words();
        if !name.is_empty() {
            self.add(None, Item::new(AccessRole::Text, "project", &name, r));
        }
    }
}

impl ProjectView {
    /// What is drawn, also what a narrow bar leaves out and what only a logo or a colour says.
    fn words(&self) -> String {
        let folder = Some(self.folder.clone()).filter(|folder| !folder.is_empty());
        let language = self.language.and_then(language_name).map(str::to_owned);
        let branch = self.branch.as_ref().filter(|name| !name.is_empty());
        let branch = branch.map(|name| format!("branch {name}"));
        let changes = self.changes.map(ChangesView::words);
        let parts = [folder, language, branch, changes];
        parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}

impl ChangesView {
    fn words(self) -> String {
        let files = match self.files {
            1 => "1 changed file".to_owned(),
            files => format!("{files} changed files"),
        };
        match (self.files, self.lines) {
            (0, None) => "changes not known".to_owned(),
            (_, None) => format!("at least {files}"),
            (0, _) => "no changes".to_owned(),
            (_, Some((added, removed))) => {
                format!("{files}, {added} lines added, {removed} removed")
            }
        }
    }
}

fn language_name(logo: LogoId) -> Option<&'static str> {
    match logo {
        LogoId::Rust => Some("Rust"),
        LogoId::Go => Some("Go"),
        LogoId::Python => Some("Python"),
        LogoId::TypeScript => Some("TypeScript"),
        LogoId::JavaScript => Some("JavaScript"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::tests::{check, only};

    #[test]
    fn the_bar_says_in_words_what_it_draws() {
        let mut view = ProjectView {
            folder: r"~\dev\DolfTerm".to_owned(),
            language: Some(LogoId::Rust),
            branch: Some("main".to_owned()),
            changes: None,
        };
        let says = |view: &ProjectView| {
            let r = RectF {
                x: 281.0,
                y: 44.0,
                w: 600.0,
                h: 33.0,
            };
            let mut tree = AccessTree::new(r);
            tree.add_project_bar(r, view);
            check(&tree);
            only(&tree, "project").name.clone()
        };
        assert_eq!(says(&view), r"~\dev\DolfTerm, Rust, branch main");
        let mut changes = |files, lines| {
            view.changes = Some(ChangesView { files, lines });
            let said = says(&view);
            said[r"~\dev\DolfTerm, Rust, branch main, ".len()..].to_owned()
        };
        assert_eq!(changes(0, Some((0, 0))), "no changes");
        let one = "1 changed file, 4 lines added, 0 removed";
        assert_eq!(changes(1, Some((4, 0))), one);
        let some = "3 changed files, 42 lines added, 7 removed";
        assert_eq!(changes(3, Some((42, 7))), some);
        // Not all of it could be compared.
        assert_eq!(changes(12, None), "at least 12 changed files");
        assert_eq!(changes(0, None), "changes not known");

        let outside = ProjectView {
            folder: "~".to_owned(),
            ..ProjectView::default()
        };
        assert_eq!(says(&outside), "~");
    }
}
