//! The terminal tabs of the window: a terminal tab is a tree of panes, each with its grid, its
//! input state and (once its starter thread delivered it) its session; [`Tabs`] keeps the tabs
//! in order with one active. Shell starts, agent lookups and session events are keyed by
//! [`PaneId`].
//!
//! The tab lifecycle of the app (opening a tab and starting its shell, switching, closing and
//! closing its session off the UI thread) is also here, as more methods of [`Terminal`].
//!
//! Security rule S19: at most [`MAX_TABS`] tabs; auto-repeat never opens or closes one
//! (`dolf_ui::shortcut`); every tab resolves its shell with `shell::resolve`; a closed tab's
//! session closes on a thread of its own, within `CLOSE_LIMIT`, without blocking the UI.

mod launch;
mod list;
mod moves;
mod pane;
mod place;
mod refused;
mod split;
mod starter;
mod tab;
mod unread;

use std::thread;
use std::time::Instant;

use dolf_session::SessionId;
use dolf_ui::PaneId;
use dolf_window::{Control, Window};
use tracing::{debug, info, warn};

use super::{Terminal, lock, merge};

pub(crate) use list::{MAX_TABS, Tabs};
pub(crate) use moves::dropped;
pub(crate) use pane::{Pane, ime_moved};
pub(crate) use place::{dragged_tree, leaf_grid, rect_size};
pub(crate) use starter::{Launched, Start, spawn_starter};
pub(crate) use tab::{Tab, TabContent, TabId, TerminalTab};

/// Width of the line between two panes, in physical pixels (E12: 1 px).
pub(crate) const SEPARATOR_PX: u32 = 1;

/// Width of the zone around a separator where a press drags it, in DIPs (E12: 6 DIP).
pub(crate) const SEPARATOR_GRAB_DIP: u32 = 6;

impl Terminal {
    /// `CloseTab`: closes the active tab; the last one closes the window.
    pub(super) fn close_active_tab(&mut self, window: &Window) -> Control {
        if self.tabs.len() <= 1 {
            return self.on_close();
        }
        match self.tabs.active().map(|tab| tab.id) {
            Some(id) => self.remove_tab(window, id),
            None => Control::Idle,
        }
    }

    /// `NextTab` (`forward`) or `PrevTab`.
    pub(super) fn cycle_tab(&mut self, window: &Window, forward: bool) -> Control {
        if self.tabs.len() <= 1 {
            return Control::Idle;
        }
        let left = self.leave_active(window);
        if forward {
            self.tabs.next();
        } else {
            self.tabs.prev();
        }
        merge(left, self.enter_active(window))
    }

    /// Activates the tab at `index`.
    pub(super) fn show_tab(&mut self, window: &Window, index: usize) -> Control {
        if index == self.tabs.active_index() || index >= self.tabs.len() {
            return Control::Idle;
        }
        let left = self.leave_active(window);
        self.tabs.activate(index);
        merge(left, self.enter_active(window))
    }

    /// Activates the tab at `index` and, if `pane` is another pane of it, focuses that pane (a
    /// sidebar row): within the active tab as any focus move (`Terminal::switch_pane`).
    pub(super) fn show_pane(
        &mut self,
        window: &Window,
        index: usize,
        pane: Option<PaneId>,
    ) -> Control {
        let term = self.tabs.iter().nth(index).and_then(Tab::terminal);
        let other = pane.filter(|&p| term.is_some_and(|t| t.focused != p && t.tree.contains(p)));
        let Some(pane) = other else {
            return self.show_tab(window, index);
        };
        if index == self.tabs.active_index() {
            return self.switch_pane(window, pane);
        }
        let left = self.leave_active(window);
        self.tabs.activate(index);
        self.tabs.focus(index, pane);
        merge(left, self.enter_active(window))
    }

    /// Before the active tab stops being active: its focused pane's pointer press is cancelled
    /// (releasing the buttons the application saw pressed) and its composition is cleared; a
    /// view forgets its hover, its press and what is composed in its prompt.
    fn leave_active(&mut self, window: &Window) -> Control {
        let releases = match self.tabs.focused_pane_mut() {
            Some(pane) => pane.pointer.cancel(),
            None => Vec::new(),
        };
        if let Some(tab) = self.tabs.active_mut() {
            if let Some(view) = tab.new_session_mut() {
                view.forget_pointer();
                view.prompt.set_composition(None);
            }
            if let Some(usage) = tab.usage_mut() {
                usage.forget_pointer();
            }
        }
        // The buttons the old tab's terminal owned are no one's now.
        self.chrome.on_terminal_cancel();
        let control = self.apply_pointer(window, releases);
        self.clear_composition();
        control
    }

    /// The tab just activated: the chrome laid out again (the tab count may have changed), every
    /// pane of the tab rendered, its focused pane's bell cleared and its title shown. A terminal
    /// tab becomes the one whose folder the next New session starts in, and its focused pane's
    /// agent Done is seen (cleared).
    fn enter_active(&mut self, window: &Window) -> Control {
        self.relayout(window, self.client);
        if let Some(tab) = self.tabs.active_mut() {
            let id = tab.id;
            if let Some(pane) = tab.focused_pane_mut() {
                pane.bell = false;
                pane.agent.on_activate(Instant::now());
                self.last_shell_tab = Some(id);
            }
        }
        self.render_visible();
        self.show_title(window);
        self.refresh_usage();
        self.redraw()
    }

    /// Removes the tab `id` and closes the sessions of all its panes; activates its neighbour if
    /// it was active. `Exit` when it was the last tab.
    pub(super) fn remove_tab(&mut self, window: &Window, id: TabId) -> Control {
        // The place a dragged tab goes back to is counted with this one.
        self.cancel_tab_drag();
        let was_active = self.tabs.active().is_some_and(|tab| tab.id == id);
        let mut control = Control::Idle;
        if was_active && !self.closing {
            control = self.leave_active(window);
        }
        let Some(index) = self.tabs.index_of(id) else {
            return control;
        };
        for session in self.tabs.close(id) {
            self.close_session(session);
        }
        // Tab indices moved: a press or hover on one would act on its neighbour.
        self.chrome.on_tab_removed();
        info!(tab = id.0, index, tabs = self.tabs.len(), "tab closed");
        if self.tabs.is_empty() {
            return Control::Exit;
        }
        if was_active && !self.closing {
            control = merge(control, self.enter_active(window));
        } else {
            // One tab fewer in the title bar and the sidebar.
            self.relayout(window, self.client);
            control = merge(control, self.redraw());
        }
        control
    }

    /// Takes `session` out of the manager and closes it on a thread of its own (S19), which
    /// `Shared::shutdown` joins. Nothing to do once the window's closer took the manager.
    fn close_session(&self, session: SessionId) {
        let taken = lock(&self.shared.sessions)
            .as_mut()
            .and_then(|m| m.take(session));
        let Some(taken) = taken else {
            return;
        };
        taken.begin_close();
        let closer = thread::Builder::new()
            .name("dolf-close-tab".into())
            .spawn(move || {
                let status = taken.close();
                debug!(
                    session = session.0,
                    kind = super::exit_kind(&status),
                    "tab session closed"
                );
            });
        match closer {
            Ok(handle) => self.shared.keep(handle),
            // The closure, and with it the session, was dropped: dropping closes it here.
            Err(err) => warn!(code = err.raw_os_error(), "tab closer not started"),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
