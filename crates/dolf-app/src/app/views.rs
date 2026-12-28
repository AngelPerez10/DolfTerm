//! The view tabs of the window (3.4): New session, and Agent usage (Task 9). A view runs
//! nothing: its keys and its pointer never reach a session.
//!
//! New session shows a folder (where Open terminal starts the shell), its git branch, a prompt
//! (dropped with the view), and the agent and permissions pickers:
//! - the folder comes from the last active terminal tab, else the configuration, else the
//!   profile; the picker (only from a focused click, S20/S22) gives one that is validated as a
//!   `starting_directory` and must be on a drive letter before it is used;
//! - the branch is read from `.git/HEAD` (S23) on a detached `dolf-git` thread, only for a
//!   drive-letter folder (never a UNC or device path); a result for a closed tab or an older
//!   folder is dropped;
//! - Open terminal (or Enter with nothing written) saves the folder and the agent in
//!   `state.toml` on the single `dolf-state` writer thread and turns the tab into a terminal tab
//!   in the folder;
//! - the send button (or Enter with a prompt) does the same with the agent at work in it, and
//!   the shell once the agent ends (`ask`, S28).
//!
//! Agent usage (spec §6.5) is the one tab the title bar's chart icon opens or activates. It shows
//! what [`super::usage`] reads; only a debug build launched with `--dev-usage-fixture` shows the
//! sample data instead (S24). Its summary is computed when the data, the range or the agent
//! filter change, never on a hover, a scroll or a frame.
//!
//! Every view action goes through the focus gate of S20. Folder paths, branches and agent names
//! (and every name and number of the usage data) are drawn, never logged (D24).

mod ask;
mod keys;
mod new_session;
mod state_file;
mod usage;

use dolf_window::{Control, MouseButton, Window, WindowEvent};
use tracing::debug;

use super::tabs::{Pane, Tab, TabContent};
use super::{Terminal, merge};
use crate::host::chrome_click_accepted;

pub(super) use keys::VK_RETURN;
pub(crate) use keys::ViewHeld;
pub(crate) use new_session::{
    NEW_SESSION_TITLE, NewSessionState, acceptable_folder, action_of, agent_index, initial_folder,
};
pub(crate) use state_file::BranchRead;
pub(crate) use usage::{USAGE_TITLE, UsageState, usage_action};

/// The label of `pane` in its sidebar row (what `tab_label` shows of its title or shell).
pub(crate) fn pane_label(pane: &Pane) -> &str {
    dolf_ui::tab_label(&pane.title, &pane.shell_name)
}

/// The label of `tab` in the title bar (for a terminal, its focused pane's label).
pub(crate) fn tab_label(tab: &Tab) -> &str {
    match &tab.content {
        TabContent::Terminal(_) => tab.focused_pane().map_or("", pane_label),
        TabContent::NewSession(_) => NEW_SESSION_TITLE,
        TabContent::Usage(_) => USAGE_TITLE,
    }
}

/// The title the window shows for `tab` (before the `" — DolfTerm"` suffix): the focused
/// pane's shell title (none when empty), or the view's label.
pub(crate) fn window_label(tab: &Tab) -> &str {
    match &tab.content {
        TabContent::Terminal(_) => tab.title(),
        TabContent::NewSession(_) | TabContent::Usage(_) => tab_label(tab),
    }
}

impl Terminal {
    /// A pointer event in the pane of a view (the router gave it to the pane): hover, press
    /// and click on New session's elements, or on Agent usage's (plus its wheel).
    pub(super) fn view_pointer(&mut self, window: &Window, event: &WindowEvent) -> Control {
        let (WindowEvent::MouseDown { x, y, .. }
        | WindowEvent::MouseUp { x, y, .. }
        | WindowEvent::MouseMove { x, y, .. }
        | WindowEvent::Wheel { x, y, .. }) = *event
        else {
            return Control::Idle;
        };
        let p = self.chrome.to_dip(x, y);
        if self.tabs.active().and_then(Tab::usage).is_some() {
            return self.usage_pointer(window, event, p);
        }
        let Some(view) = self.tabs.active_mut().and_then(Tab::new_session_mut) else {
            return Control::Idle;
        };
        let hit = view.hit(p);
        let (redraw, action) = match *event {
            WindowEvent::MouseMove { .. } => (view.on_move(hit), None),
            WindowEvent::MouseDown {
                button: MouseButton::Left,
                ..
            } => (view.on_down(hit), None),
            WindowEvent::MouseUp {
                button: MouseButton::Left,
                ..
            } => view.on_up(hit),
            _ => (false, None),
        };
        let mut control = if redraw { self.redraw() } else { Control::Idle };
        if let Some(action) = action {
            if chrome_click_accepted(self.focused) {
                control = merge(control, self.run_view_action(window, action));
            } else {
                debug!("view click ignored: window not focused");
            }
        }
        control
    }

    /// The pointer left the view's pane: its hover ends; `true` if it was shown.
    pub(super) fn view_pointer_left(&mut self) -> bool {
        let Some(tab) = self.tabs.active_mut() else {
            return false;
        };
        if let Some(usage) = tab.usage_mut() {
            return std::mem::take(&mut usage.view.hover).is_some();
        }
        tab.new_session_mut()
            .is_some_and(|view| std::mem::take(&mut view.hover).is_some())
    }
}

#[cfg(test)]
mod tests;
