//! Assistive technology (ARCHITECTURE.md §4.20): what a UI Automation client sees of the window,
//! and what it asks.
//!
//! Nothing is built until a client asks for the window. From then on the tree is published after
//! every frame, from the same layouts and models the frame was drawn with; the window tells the
//! clients only what changed.
//!
//! A request is a click: it goes through the focus gate of S20 and runs what the click on that
//! element runs. The element is looked up again when the request arrives, so one that is gone,
//! or disabled since, does nothing (S31). Names and values are never logged (D24, S27).

mod text;

use dolf_ui::views::usage::{UsageAccess, UsageLayout};
use dolf_ui::{
    AccessTarget, AccessTree, ChromeAccess, ChromeHit, ChromeState, NewSessionHit, PaneAccess,
    SearchHit, display_title, padding_px,
};
use dolf_window::{
    AccessAction, AccessFocus, AccessNode, AccessRequest, AccessText, Control, MouseButton, Window,
};
use tracing::debug;

use self::text::Place;
use super::fields::{FieldId, Focus, Overlay};
use super::frame::rect_origin;
use super::tabs::{Pane, Tab, TerminalTab};
use super::{Terminal, chrome, merge, views, with_session};
use crate::host::chrome_click_accepted;

impl Terminal {
    /// A client asked for the window for the first time: it sees the interface in the answer.
    pub(super) fn on_access_started(&mut self, window: &Window) -> Control {
        let (state, overlay) = (self.chrome_state(), self.overlay());
        self.publish_access(window, &state, &overlay);
        self.pending_frame()
    }

    /// Shows the clients, if there are any, what a frame drew with `state` and `overlay`.
    pub(super) fn publish_access(&self, window: &Window, state: &ChromeState, overlay: &Overlay) {
        if window.access_active() {
            window.publish_access(self.access_tree(state, overlay).into_nodes());
        }
    }

    fn access_tree(&self, state: &ChromeState, overlay: &Overlay) -> AccessTree {
        self.access_builds.set(self.access_builds.get() + 1);
        let layout = self.chrome.layout();
        let keys: Vec<u64> = self.tabs.iter().map(|tab| tab.id.0).collect();
        let mut tree = AccessTree::new(layout.client);
        tree.add_chrome(&ChromeAccess {
            layout,
            state,
            tab_keys: &keys,
            single_pane: self.single_pane(),
            search: overlay.sidebar_search(&self.fields),
        });
        let Some(tab) = self.tabs.active() else {
            return tree;
        };
        if let Some(term) = tab.terminal() {
            if let Some(project) = self.project_view() {
                tree.add_project_bar(self.chrome.project_bar(), &project);
            }
            self.access_panes(&mut tree, term, overlay);
        }
        if let Some((bar, view)) = overlay.bar(self.search.as_ref()) {
            tree.add_search_bar(bar, &view);
        }
        // Before its first frame the view has no layout: it comes with that frame.
        if let Some(view) = tab.new_session()
            && let Some((drawn, _)) = &view.drawn
        {
            let model = view.model(&self.chrome.agents, overlay.pane_focused);
            let prompt = overlay.view(FieldId::Prompt, &view.prompt, view.prompt_laid.as_ref());
            tree.add_new_session(drawn, &model, &prompt);
        }
        if let Some(usage) = tab.usage() {
            tree.add_usage(&UsageAccess {
                layout: &UsageLayout::compute(layout.pane, &usage.summary, &usage.view),
                summary: &usage.summary,
                data: &usage.data,
                state: &usage.view,
                focused: overlay.pane_focused,
            });
        }
        tree
    }

    fn access_panes(&self, tree: &mut AccessTree, term: &TerminalTab, overlay: &Overlay) {
        let leaves = term.tree.leaves();
        let panes = leaves.into_iter().filter_map(|id| term.pane(id));
        tree.add_panes(panes.map(|pane| {
            let shown = PaneAccess {
                id: pane.id,
                title: display_title(views::pane_label(pane), pane.agent.agent().is_some()),
                folder: &pane.folder,
                rect: self.chrome.rect_to_dip(pane.rect),
                focused: overlay.pane_focused && pane.id == term.focused,
            };
            (shown, self.pane_text(pane))
        }));
    }

    /// What `pane` shows. Read from its session and not from the frame: this only runs with a
    /// client, and a frame has no lines nor marks. Its next output draws another frame.
    fn pane_text(&self, pane: &Pane) -> AccessText {
        let scale = self.scale();
        let (x, y) = rect_origin(pane.rect);
        let pad = padding_px(self.dpi);
        let cell = self
            .metrics()
            .map_or((0.0, 0.0), |m| (m.width_px, m.height_px));
        let shown = with_session(&self.shared, pane.session, |s| {
            s.read_terminal(|t| (t.page(), t.size().cols))
        });
        let (shown, columns) = shown.unzip();
        let place = Place {
            origin: ((x + pad) / scale, (y + pad) / scale),
            cell: (cell.0 / scale, cell.1 / scale),
            columns: columns.unwrap_or_default(),
            typed: pane.typed,
            keys: pane.keys,
        };
        text::text(shown, place)
    }

    /// Carries out what a client asks of an element, if it can still be done.
    pub(super) fn on_access(&mut self, window: &Window, request: &AccessRequest) -> Control {
        // Security rule S20: any program of the user can be a client; as with a click, it only
        // acts on the window the user is in.
        if !chrome_click_accepted(self.focused) {
            debug!("access request ignored: window not focused");
            return self.pending_frame();
        }
        let tree = self.access_tree(&self.chrome_state(), &self.overlay());
        let Some((node, Some(target))) = tree.get(request.id) else {
            debug!("access request ignored: the element is gone");
            return self.pending_frame();
        };
        let possible = can(node, &request.action);
        debug!(action = ?request.action, tag = node.tag, possible, "access request");
        if !possible {
            return self.pending_frame();
        }
        let control = match &request.action {
            AccessAction::Press
            | AccessAction::Select
            | AccessAction::Expand
            | AccessAction::Collapse => self.access_click(window, target),
            AccessAction::Focus => self.access_focus(window, target),
            AccessAction::SetValue(text) => match field_of(target) {
                Some(id) => self.write_field(window, id, text),
                None => Control::Idle,
            },
        };
        merge(control, self.pending_frame())
    }

    /// A click on `target`: the focus goes where the click takes it, then its action runs.
    fn access_click(&mut self, window: &Window, target: AccessTarget) -> Control {
        match target {
            AccessTarget::Chrome(ChromeHit::Caption(button)) => {
                window.click_caption(button);
                Control::Idle
            }
            AccessTarget::Chrome(hit) => match chrome::action(hit, MouseButton::Left) {
                Some(action) => self.run_chrome_action(window, action),
                None => Control::Idle,
            },
            AccessTarget::Search(hit) => {
                self.set_focus(Focus::Search);
                self.click_bar(window, hit)
            }
            AccessTarget::NewSession(hit) => {
                if !self.press_view(Some(hit)) {
                    return Control::Idle;
                }
                self.close_other_menu(hit);
                match views::action_of(hit) {
                    Some(action) => self.run_view_action(window, action),
                    None => Control::Idle,
                }
            }
            AccessTarget::Usage(hit) => {
                self.set_focus(Focus::Content);
                match views::usage_action(hit) {
                    Some(action) => self.run_usage_action(window, action),
                    None => Control::Idle,
                }
            }
            AccessTarget::Pane(_) | AccessTarget::View => self.access_focus(window, target),
        }
    }

    /// With a menu open, a press out of it closes it. A client does not have to press twice.
    fn close_other_menu(&mut self, hit: NewSessionHit) {
        let of_a_menu = matches!(
            hit,
            NewSessionHit::AgentSelector
                | NewSessionHit::AgentItem(_)
                | NewSessionHit::PermissionsSelector
                | NewSessionHit::PermissionsItem(_)
        );
        if !of_a_menu && let Some(view) = self.tabs.active_mut().and_then(Tab::new_session_mut) {
            self.needs_frame |= view.menu.take().is_some();
        }
    }

    /// Gives the keys to `target`.
    fn access_focus(&mut self, window: &Window, target: AccessTarget) -> Control {
        if let Some(id) = field_of(target) {
            if id == FieldId::Prompt {
                self.close_other_menu(NewSessionHit::Prompt);
            }
            self.focus_field(id);
            return Control::Idle;
        }
        match target {
            AccessTarget::Pane(pane) => {
                self.set_focus(Focus::Content);
                self.show_pane(window, self.tabs.active_index(), Some(pane))
            }
            AccessTarget::View => {
                self.set_focus(Focus::Content);
                self.leave_prompt();
                Control::Idle
            }
            _ => Control::Idle,
        }
    }
}

/// Whether `action` changes anything in `node`: a click on what is already chosen, or on the
/// selector of a menu that is already as asked, would do something else.
fn can(node: &AccessNode, action: &AccessAction) -> bool {
    node.enabled
        && match action {
            AccessAction::Press => node.press,
            AccessAction::Select => node.selected == Some(false),
            AccessAction::Expand => node.expanded == Some(false),
            AccessAction::Collapse => node.expanded == Some(true),
            AccessAction::Focus => node.focus != AccessFocus::Never,
            AccessAction::SetValue(_) => node.value.as_ref().is_some_and(|v| v.editable),
        }
}

/// The text field `target` is, if it is one.
fn field_of(target: AccessTarget) -> Option<FieldId> {
    match target {
        AccessTarget::Chrome(ChromeHit::Search) => Some(FieldId::Sidebar),
        AccessTarget::Search(SearchHit::Field) => Some(FieldId::Search),
        AccessTarget::NewSession(NewSessionHit::Prompt) => Some(FieldId::Prompt),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use dolf_window::{AccessId, AccessRole, AccessValue};

    use super::*;

    fn asked(node: &AccessNode) -> Vec<AccessAction> {
        let every = [
            AccessAction::Press,
            AccessAction::Select,
            AccessAction::Expand,
            AccessAction::Collapse,
            AccessAction::Focus,
            AccessAction::SetValue(String::new()),
        ];
        every.into_iter().filter(|a| can(node, a)).collect()
    }

    #[test]
    fn only_what_would_change_something_is_done() {
        let plain = AccessNode::new(AccessId(1), AccessRole::Button, "test", "Test");
        assert_eq!(asked(&plain), []);
        let node = |change: fn(&mut AccessNode)| {
            let mut node = plain.clone();
            change(&mut node);
            asked(&node)
        };
        assert_eq!(node(|n| n.press = true), [AccessAction::Press]);
        assert_eq!(node(|n| n.selected = Some(false)), [AccessAction::Select]);
        assert_eq!(node(|n| n.selected = Some(true)), []);
        assert_eq!(node(|n| n.expanded = Some(false)), [AccessAction::Expand]);
        assert_eq!(node(|n| n.expanded = Some(true)), [AccessAction::Collapse]);
        assert_eq!(node(|n| n.focus = AccessFocus::Can), [AccessAction::Focus]);
        let value = |editable| AccessValue {
            text: String::new(),
            editable,
        };
        let mut field = plain.clone();
        field.value = Some(value(false));
        assert_eq!(asked(&field), []);
        field.value = Some(value(true));
        assert_eq!(asked(&field), [AccessAction::SetValue(String::new())]);
        // Disabled since the client saw it.
        field.press = true;
        field.enabled = false;
        assert_eq!(asked(&field), []);
    }
}
