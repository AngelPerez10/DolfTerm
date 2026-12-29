//! What assistive technology sees of a header: what it says, in words, and its buttons, also the
//! ones that only show under the pointer.

use dolf_render::LogoId;
use dolf_window::AccessRole;

use super::{ChangesView, HeaderButton, PaneHeader, ProjectView, header_button};
use crate::access::{AccessTarget, AccessTree, Item};

impl AccessTree {
    /// Adds the header `h`.
    pub fn add_pane_header(&mut self, h: &PaneHeader) {
        let name = Some(h.name.as_str()).filter(|name| !name.is_empty());
        let name = name.unwrap_or("Terminal");
        let key = h.pane.0;
        let group = Item::new(AccessRole::Group, "pane-header", name, h.rect).key(key);
        let group = Some(self.add(None, group));
        let words = h.project.words();
        if !words.is_empty() {
            let text = Item::new(AccessRole::Text, "project", &words, h.rect).key(key);
            self.add(group, text);
        }
        for &button in h.mode.buttons() {
            let Some(place) = header_button(h.rect, h.mode, button) else {
                continue;
            };
            let (name, detail) = h.button_name(button);
            let item = Item::new(AccessRole::Button, tag(button), name, place)
                .key(key)
                .help(detail)
                .enabled(h.enabled(button))
                .press(AccessTarget::Header(h.pane, button));
            self.add(group, item);
        }
    }
}

fn tag(button: HeaderButton) -> &'static str {
    match button {
        HeaderButton::SplitRight => "pane-split-right",
        HeaderButton::SplitDown => "pane-split-down",
        HeaderButton::Maximize => "pane-maximize",
        HeaderButton::Close => "pane-close",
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
    use crate::access::tests::{check, only, tagged, target};
    use crate::pane_header::tests::{header, wide};
    use crate::{HeaderMode, NoSplit, PaneId};

    fn tree(headers: &[PaneHeader]) -> AccessTree {
        let mut tree = AccessTree::new(wide(1200.0));
        for h in headers {
            tree.add_pane_header(h);
        }
        check(&tree);
        tree
    }

    #[test]
    fn the_header_says_in_words_what_it_draws() {
        let mut h = header(900.0);
        h.project.changes = None;
        let says = |h: &PaneHeader| only(&tree(std::slice::from_ref(h)), "project").name.clone();
        assert_eq!(says(&h), r"~\dev\DolfTerm, Rust, branch main");
        let mut changes = |files, lines| {
            h.project.changes = Some(ChangesView { files, lines });
            let said = says(&h);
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

        // Before the shell starts there is nothing to say but that it is a terminal.
        h.name.clear();
        h.project = ProjectView::default();
        let tree = tree(&[h]);
        assert_eq!(only(&tree, "pane-header").name, "Terminal");
        assert_eq!(tagged(&tree, "project").len(), 0);
    }

    #[test]
    fn every_button_is_there_for_assistive_technology() {
        let focused = header(600.0);
        // Its buttons are not drawn, and they work.
        let other = PaneHeader {
            pane: PaneId(2),
            focused: false,
            down: Some(NoSplit::NoRoom),
            ..header(600.0)
        };
        let tree = tree(&[focused, other]);
        for (tag, button) in [
            ("pane-split-right", HeaderButton::SplitRight),
            ("pane-split-down", HeaderButton::SplitDown),
            ("pane-maximize", HeaderButton::Maximize),
            ("pane-close", HeaderButton::Close),
        ] {
            let nodes = tagged(&tree, tag);
            let targets: Vec<_> = nodes.iter().map(|n| target(&tree, n)).collect();
            let wanted = [1, 2].map(|pane| Some(AccessTarget::Header(PaneId(pane), button)));
            assert_eq!(targets, wanted, "{tag}");
            assert!(nodes.iter().all(|n| n.press), "{tag}");
        }
        let down = tagged(&tree, "pane-split-down");
        assert_eq!((down[0].enabled, down[0].help), (true, "Alt+Shift+-"));
        assert_eq!((down[1].enabled, down[1].help), (false, "No room"));
    }

    #[test]
    fn a_maximized_pane_is_restored() {
        let h = PaneHeader {
            mode: HeaderMode::Maximized,
            ..header(600.0)
        };
        let tree = tree(&[h]);
        assert_eq!(only(&tree, "pane-maximize").name, "Restore");
        assert_eq!(tagged(&tree, "pane-split-right").len(), 0);
    }
}
