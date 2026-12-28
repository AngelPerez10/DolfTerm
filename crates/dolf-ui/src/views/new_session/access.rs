//! What assistive technology sees of New session.

#[cfg(test)]
mod tests;

use dolf_render::RectF;
use dolf_window::{AccessId, AccessRole};

use super::menu::{Menu, NO_AGENTS};
use super::{
    NewSessionHit, NewSessionLayout, NewSessionModel, OPEN_TERMINAL, OnEnter, Permissions, START,
};
use crate::access::{AccessTarget, AccessTree, Item, hash};
use crate::text_field::FieldView;

fn target(hit: NewSessionHit) -> AccessTarget {
    AccessTarget::NewSession(hit)
}

impl AccessTree {
    /// Adds the view drawn as `l`. It has the focus itself while the window has it and the
    /// prompt does not: Enter still does what the note says.
    pub fn add_new_session(
        &mut self,
        l: &NewSessionLayout,
        m: &NewSessionModel,
        prompt: &FieldView<'_>,
    ) {
        let view = Item::new(AccessRole::Group, "new-session-view", "New session", l.pane);
        let view = view
            .on(AccessTarget::View)
            .focusable(m.focused && !prompt.focused);
        let view = self.add(None, view);
        let inside = Some(view);
        let folder = Item::new(AccessRole::Button, "session-folder", &m.folder, l.folder);
        let folder = folder
            .help(Some("Choose folder"))
            .press(target(NewSessionHit::Folder));
        self.add(inside, folder);
        if let Some(branch) = &m.branch {
            let rect = l.branch.unwrap_or_default();
            let branch = Item::new(AccessRole::Text, "session-branch", branch, rect);
            self.add(inside, branch);
        }
        let open = Item::new(
            AccessRole::Button,
            "open-terminal",
            OPEN_TERMINAL,
            l.open_terminal,
        );
        self.add(inside, open.press(target(NewSessionHit::OpenTerminal)));
        let text = Item::new(AccessRole::Edit, "prompt", &m.placeholder(), l.prompt);
        let text = text.on(target(NewSessionHit::Prompt)).field(prompt);
        self.add(inside, text);
        let note = Item::new(AccessRole::Text, "prompt-note", &m.note(), l.note());
        self.add(inside, note);
        let enter = m.on_enter() == OnEnter::StartAgent;
        let start = Item::new(AccessRole::Button, "start-agent", START, l.send)
            .help(enter.then_some("Enter"))
            .enabled(m.can_start)
            .press(target(NewSessionHit::Send));
        self.add(inside, start);
        self.selectors(view, l, m);
    }

    fn selectors(&mut self, view: AccessId, l: &NewSessionLayout, m: &NewSessionModel) {
        let selector = |tag, name, rect, value: &str, open, hit| {
            Item::new(AccessRole::ComboBox, tag, name, rect)
                .on(target(hit))
                .selector(value, open)
        };
        let open = m.menu == Some(Menu::Agent);
        let hit = NewSessionHit::AgentSelector;
        let agent = selector("agent", "Agent", l.agent, m.agent_name(), open, hit);
        self.add(Some(view), agent);
        let hit = NewSessionHit::Model;
        let fixed = selector("model", "Model", l.model, super::MODEL, false, hit);
        self.add(Some(view), fixed.enabled(false));
        let open = m.menu == Some(Menu::Permissions);
        let hit = NewSessionHit::PermissionsSelector;
        let value = m.permissions.label();
        let asks = selector(
            "permissions",
            "Permissions",
            l.permissions,
            value,
            open,
            hit,
        );
        self.add(Some(view), asks);
        self.menu(view, l, m);
    }

    /// The rows of the open menu.
    fn menu(&mut self, view: AccessId, l: &NewSessionLayout, m: &NewSessionModel) {
        let (Some(open), Some(first), Some(last)) = (m.menu, l.menu.first(), l.menu.last()) else {
            return;
        };
        let rect = RectF {
            h: last.y + last.h - first.y,
            ..*first
        };
        let name = match open {
            Menu::Agent => "Agent",
            Menu::Permissions => "Permissions",
        };
        let menu = Item::new(AccessRole::List, "menu", name, rect);
        let menu = Some(self.add(Some(view), menu));
        let row = |i: usize, name: &str| {
            let rect = l.menu.get(i).copied().unwrap_or_default();
            // The same place in the other menu is another thing.
            let key = [
                u64::from(open == Menu::Agent),
                u64::try_from(i).unwrap_or(u64::MAX),
            ];
            Item::new(AccessRole::ListItem, "menu-item", name, rect)
                .key(hash(key.into_iter().flat_map(u64::to_le_bytes)))
        };
        match open {
            Menu::Agent if m.agents.is_empty() => {
                self.add(menu, row(0, NO_AGENTS).enabled(false));
            }
            // Pressed, the chosen one closes the menu too.
            Menu::Agent => {
                for (i, (name, _)) in m.agents.iter().enumerate() {
                    let item = row(i, name).press(target(NewSessionHit::AgentItem(i)));
                    self.add(menu, item.choice(m.selected == Some(i)));
                }
            }
            Menu::Permissions => {
                for (i, mode) in Permissions::ALL.into_iter().enumerate() {
                    let item =
                        row(i, mode.label()).press(target(NewSessionHit::PermissionsItem(mode)));
                    self.add(menu, item.choice(m.permissions == mode));
                }
            }
        }
    }
}
