//! What assistive technology sees of the search bar, and the names of its buttons.

use dolf_window::AccessRole;

use super::{PLACEHOLDER, SearchBarLayout, SearchBarView, SearchHit};
use crate::access::{AccessTarget, AccessTree, Item};

/// The name of a button of the bar and its shortcut; `None` for what is not one.
#[must_use]
pub fn search_name(hit: SearchHit) -> Option<(&'static str, &'static str)> {
    match hit {
        SearchHit::Next => Some(("Next match", "Enter")),
        SearchHit::Previous => Some(("Previous match", "Shift+Enter")),
        SearchHit::Close => Some(("Close", "Esc")),
        SearchHit::Field | SearchHit::Bar => None,
    }
}

impl AccessTree {
    /// Adds the search bar, which is over the pane it searches.
    pub fn add_search_bar(&mut self, l: &SearchBarLayout, v: &SearchBarView<'_>) {
        let bar = Item::new(AccessRole::Group, "find", PLACEHOLDER, l.bar);
        let bar = Some(self.add(None, bar));
        let field = Item::new(AccessRole::Edit, "find-text", PLACEHOLDER, l.field);
        let field = field
            .on(AccessTarget::Search(SearchHit::Field))
            .field(&v.field);
        self.add(bar, field);
        if !v.count.is_empty() {
            let count = Item::new(AccessRole::Text, "find-count", v.count, l.count);
            self.add(bar, count);
        }
        for (tag, hit, enabled) in [
            ("find-next", SearchHit::Next, v.found),
            ("find-previous", SearchHit::Previous, v.found),
            ("find-close", SearchHit::Close, true),
        ] {
            let Some((name, shortcut)) = search_name(hit) else {
                continue;
            };
            let button = Item::new(AccessRole::Button, tag, name, l.rect_of(hit))
                .help(Some(shortcut))
                .enabled(enabled)
                .press(AccessTarget::Search(hit));
            self.add(bar, button);
        }
    }
}

#[cfg(test)]
mod tests;
