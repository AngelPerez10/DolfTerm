//! What assistive technology sees of the title bar and the sidebar.

#[cfg(test)]
mod tests;

use dolf_render::{LogoId, RectF};
use dolf_window::{AccessId, AccessRole, CaptionButton};

use super::filter::{self, StatusFilter};
use super::names::{ChromeNow, chrome_name};
use super::sidebar::{
    AGENTS, ListItem, NOTHING_RUNS, SidebarParts, display_title, folded, is_active, list_items,
    live_groups, status_label,
};
use super::{ChromeHit, ChromeLayout, ChromeState};
use crate::access::{AccessTarget, AccessTree, Item, hash};
use crate::text_field::FieldView;

/// The chrome to describe.
#[derive(Clone, Copy)]
pub struct ChromeAccess<'a> {
    pub layout: &'a ChromeLayout,
    pub state: &'a ChromeState,
    /// What tells each tab from any other one there was, in the order of the tabs.
    pub tab_keys: &'a [u64],
    /// The active tab has a single pane, or none.
    pub single_pane: bool,
    /// The search box of the sidebar.
    pub search: FieldView<'a>,
}

/// Never the titles nor the folders (S17).
impl std::fmt::Debug for ChromeAccess<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChromeAccess")
            .field("tabs", &self.tab_keys.len())
            .finish_non_exhaustive()
    }
}

impl AccessTree {
    /// Adds the title bar and, when it is open, the sidebar.
    pub fn add_chrome(&mut self, c: &ChromeAccess<'_>) {
        let bar = Item::new(
            AccessRole::Group,
            "title-bar",
            "Title bar",
            c.layout.title_bar,
        );
        let bar = self.add(None, bar);
        self.button(c, bar, "sidebar-toggle", ChromeHit::SidebarToggle);
        self.tabs(c, bar);
        for (tag, hit) in [
            ("new-tab", ChromeHit::NewTab),
            ("usage", ChromeHit::Usage),
            ("activity", ChromeHit::Activity),
            ("globe", ChromeHit::Globe),
            ("minimize", ChromeHit::Caption(CaptionButton::Minimize)),
            ("maximize", ChromeHit::Caption(CaptionButton::Maximize)),
            ("close", ChromeHit::Caption(CaptionButton::Close)),
        ] {
            self.button(c, bar, tag, hit);
        }
        if let (Some(rect), Some(parts)) = (c.layout.sidebar, c.layout.sidebar_parts) {
            self.sidebar(c, rect, &parts);
        }
    }

    /// A button of the chrome, with the name and the place of its tooltip.
    fn button(
        &mut self,
        c: &ChromeAccess<'_>,
        parent: AccessId,
        tag: &'static str,
        hit: ChromeHit,
    ) {
        let rect = c.layout.button_rect(hit, c.state.active);
        self.button_at(c, parent, (tag, 0), hit, rect.unwrap_or_default());
    }

    fn button_at(
        &mut self,
        c: &ChromeAccess<'_>,
        parent: AccessId,
        (tag, key): (&'static str, u64),
        hit: ChromeHit,
        rect: RectF,
    ) {
        let now = ChromeNow {
            sidebar_open: c.state.sidebar_open,
            maximized: c.state.maximized,
            active: c.state.active,
            single_pane: c.single_pane,
        };
        let (name, help) = chrome_name(hit, now).unwrap_or_default();
        let item = Item::new(AccessRole::Button, tag, name, rect)
            .key(key)
            .help(help)
            .enabled(does_something(hit))
            .press(AccessTarget::Chrome(hit));
        self.add(Some(parent), item);
    }

    /// Every tab, also the ones that do not fit.
    fn tabs(&mut self, c: &ChromeAccess<'_>, bar: AccessId) {
        let (l, s) = (c.layout, c.state);
        let row = l
            .tabs
            .first()
            .zip(l.tabs.last())
            .map(|(first, last)| RectF {
                w: last.x + last.w - first.x,
                ..*first
            });
        let row = Item::new(AccessRole::TabList, "tabs", "Tabs", row.unwrap_or_default());
        let row = self.add(Some(bar), row);
        for (i, (tab, &key)) in s.tabs.iter().zip(c.tab_keys).enumerate() {
            let slot = l.slot_of(i, s.active);
            let place = |of: &[RectF]| slot.and_then(|slot| of.get(slot).copied());
            let mut name = tab.title.clone();
            if tab.bell {
                name.push_str(", bell");
            }
            let rect = place(&l.tabs).unwrap_or_default();
            let item = Item::new(AccessRole::Tab, "tab", &name, rect)
                .key(key)
                .on(AccessTarget::Chrome(ChromeHit::Tab(i)))
                .choice(i == s.active);
            let tab = self.add(Some(row), item);
            let rect = place(&l.tab_close).unwrap_or_default();
            self.button_at(c, tab, ("tab-close", key), ChromeHit::TabClose(i), rect);
        }
    }

    fn sidebar(&mut self, c: &ChromeAccess<'_>, rect: RectF, parts: &SidebarParts) {
        let sidebar = Item::new(AccessRole::Group, "sidebar", "Sidebar", rect);
        let sidebar = self.add(None, sidebar);
        let hit = ChromeHit::NewSession;
        self.button_at(c, sidebar, ("new-session", 0), hit, parts.new_session);
        self.button(c, sidebar, "folder", ChromeHit::Folder);
        let search = Item::new(
            AccessRole::Edit,
            "sidebar-search",
            filter::SEARCH_PLACEHOLDER,
            parts.search,
        );
        let search = search
            .on(AccessTarget::Chrome(ChromeHit::Search))
            .field(&c.search);
        self.add(Some(sidebar), search);
        self.segments(c, sidebar, parts.segments);
        self.sessions(c.state, sidebar, parts.list);
    }

    fn segments(&mut self, c: &ChromeAccess<'_>, sidebar: AccessId, rect: RectF) {
        let view = &c.state.sidebar.filter;
        let group = Item::new(AccessRole::Group, "status", "Status", rect);
        let group = self.add(Some(sidebar), group);
        for (status, tag) in [
            (StatusFilter::All, "status-all"),
            (StatusFilter::Waiting, "status-waiting"),
            (StatusFilter::Working, "status-working"),
        ] {
            let hit = ChromeHit::Status(status);
            let help = chrome_name(hit, ChromeNow::default()).and_then(|(_, help)| help);
            let name = match view.counts.of(status) {
                0 => filter::label(status).to_owned(),
                n => format!("{} {n}", filter::label(status)),
            };
            let place = filter::status_rect(rect, status).unwrap_or_default();
            let item = Item::new(AccessRole::Radio, tag, &name, place)
                .help(help)
                .enabled(does_something(hit))
                .on(AccessTarget::Chrome(hit))
                .choice(status == view.selected);
            self.add(Some(group), item);
        }
    }

    /// Every session the filter leaves, also the ones that do not fit, in their folders.
    fn sessions(&mut self, s: &ChromeState, sidebar: AccessId, rect: RectF) {
        let list = Item::new(AccessRole::List, "sessions", "Sessions", rect);
        let list = self.add(Some(sidebar), list);
        let groups = live_groups(s);
        if groups.is_empty() {
            let lines = if s.sidebar.filter.hidden > 0 {
                filter::NO_MATCHES.to_owned()
            } else {
                NOTHING_RUNS.join(". ")
            };
            let note = Item::new(AccessRole::Text, "sessions-note", &lines, rect);
            self.add(Some(list), note);
            return;
        }
        let shown = list_items(rect, s);
        for (g, (folder, rows)) in groups.iter().enumerate() {
            let here = |it: ListItem| match it {
                ListItem::Header { group, rect } => (group == g).then_some(rect),
                ListItem::Row { row, rect } => rows.contains(&row).then_some(rect),
            };
            let all = shown.iter().copied().filter_map(here).reduce(around);
            // As they are grouped: two groups never have the same key.
            let key = hash(folded(folder).flat_map(|c| u32::from(c).to_le_bytes()));
            let group = Item::new(
                AccessRole::Group,
                "session-folder",
                folder,
                all.unwrap_or_default(),
            );
            let group = self.add(Some(list), group.key(key));
            for &row in rows {
                let rect = shown.iter().find_map(|it| match *it {
                    ListItem::Row { row: r, rect } if r == row => Some(rect),
                    _ => None,
                });
                self.session(s, group, row, rect.unwrap_or_default());
            }
        }
    }

    fn session(&mut self, s: &ChromeState, folder: AccessId, row: usize, rect: RectF) {
        let view = &s.sidebar.rows[row];
        let mut name = display_title(&view.title, view.logo != LogoId::Terminal).to_owned();
        // The logo says which agent it is.
        let agent = AGENTS.iter().find(|(_, logo)| *logo == view.logo);
        let status = status_label(view.status);
        for part in agent.map(|(agent, _)| *agent).into_iter().chain(status) {
            name.push_str(", ");
            name.push_str(part);
        }
        let hit = ChromeHit::SessionRow {
            tab: view.tab,
            pane: view.pane,
        };
        let item = Item::new(AccessRole::ListItem, "session", &name, rect)
            .key(view.pane.0)
            .on(AccessTarget::Chrome(hit))
            .choice(is_active(s, view));
        self.add(Some(folder), item);
    }
}

/// Whether a click on `hit` does something already.
fn does_something(hit: ChromeHit) -> bool {
    !matches!(
        hit,
        ChromeHit::Activity
            | ChromeHit::Globe
            | ChromeHit::Folder
            | ChromeHit::Status(StatusFilter::Waiting)
    )
}

/// The smallest rectangle around both.
fn around(a: RectF, b: RectF) -> RectF {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    RectF {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}
