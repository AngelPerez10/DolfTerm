//! Splitting a tab, moving between its panes and closing them.

use std::time::Instant;

use dolf_session::SessionId;
use dolf_ui::{FocusDir, PaneId, PaneTree, SplitDir};
use dolf_window::{Control, Window};
use tracing::{debug, info, warn};

use super::SEPARATOR_PX;
use super::list::Tabs;
use super::pane::{enter_state, leave_state};
use super::starter::{Start, spawn_starter};
use super::tab::{Tab, TabId, TerminalTab};
use crate::app::chrome::Chrome;
use crate::app::{Terminal, merge};

/// What taking a pane out of its tab left to do.
#[derive(Debug)]
pub(crate) struct TakenPane {
    /// The pane's session, once started: the caller closes it.
    pub(crate) session: Option<SessionId>,
    /// The pane had the focus of the active tab: its sibling has it now.
    pub(crate) refocused: bool,
}

/// Takes the pane `pane` out of the terminal tab `tab`, which keeps its other panes; `None`,
/// changing nothing, when it is the tab's only pane (closing it closes the tab) or unknown.
///
/// A press the pane owned (it had the focus of the active tab) ends without a release: the pane
/// and its session are going, so nothing is reported to it, and the buttons go back to the
/// chrome's router. The sibling that takes the focus never got that press.
pub(crate) fn take_pane(
    tabs: &mut Tabs,
    chrome: &mut Chrome,
    tab: TabId,
    pane: PaneId,
) -> Option<TakenPane> {
    let active = tabs.active().is_some_and(|t| t.id == tab);
    let term = tabs.by_id(tab)?.terminal_mut()?;
    let focused = term.focused == pane;
    let removed = term.remove(pane)?;
    let refocused = active && focused;
    if refocused {
        chrome.on_terminal_cancel();
    }
    Some(TakenPane {
        session: removed.session,
        refocused,
    })
}

impl Terminal {
    /// `SplitAuto` (`dir` is `None`: along the longer side), `SplitDown` or `SplitRight` (E12), or
    /// the buttons of a header (E17): splits the pane `pane` of the active tab (`None`: the one
    /// with the focus), and the new pane, which takes the focus, starts the default shell in the
    /// folder its shell is in. Refused, doing nothing, when [`TerminalTab::no_split`] says why.
    pub(in crate::app) fn split_pane(
        &mut self,
        window: &Window,
        pane: Option<PaneId>,
        dir: Option<SplitDir>,
    ) -> Control {
        let Some(cell) = self.metrics() else {
            return Control::Idle;
        };
        let (area, dpi) = (self.chrome.terminal_rect(), self.dpi);
        let Some(tab) = self.tabs.active().filter(|t| t.is_terminal()).map(|t| t.id) else {
            return Control::Idle;
        };
        let new = self.tabs.next_pane_id();
        let Some(term) = self.tabs.active_mut().and_then(Tab::terminal_mut) else {
            return Control::Idle;
        };
        let from = pane.unwrap_or(term.focused);
        let Some(cwd) = term.pane(from).map(|from| from.cwd.clone()) else {
            return Control::Idle;
        };
        // Its place among the others, also while it is maximized.
        let leaves = term.tree.layout(area, SEPARATOR_PX).panes;
        let leaf = leaves.iter().find(|(id, _)| *id == from);
        let longer = leaf.map_or(SplitDir::Right, |&(_, leaf)| PaneTree::auto_dir(leaf));
        let dir = dir.unwrap_or(longer);
        if let Err(why) = term.split((from, new), dir, area, cell, dpi) {
            debug!(
                tab = tab.0,
                pane = from.0,
                panes = term.panes.len(),
                ?why,
                "split refused"
            );
            return Control::Idle;
        }
        let panes = term.panes.len();
        self.relayout(window, self.client);
        let Some(pane) = self.tabs.pane_mut(tab, new) else {
            return Control::Idle;
        };
        // The session is spawned with the grid the layout gave the new pane.
        pane.spawn_grid = pane.screen.grid();
        let grid = pane.spawn_grid;
        let started = spawn_starter(
            &self.shared,
            &self.waker,
            &self.config,
            self.session_config.clone(),
            new,
            grid,
            Start {
                cwd,
                ..Start::default()
            },
        );
        if let Err(err) = started {
            warn!(error = %err, "pane not opened");
            if let Some(term) = self.tabs.by_id(tab).and_then(Tab::terminal_mut) {
                let _ = term.remove(new);
            }
            self.relayout(window, self.client);
            self.render_visible();
            return self.redraw();
        }
        info!(tab = tab.0, pane = new.0, panes, "pane split");
        self.switch_pane(window, new)
    }

    /// `FocusPane` (`Alt+arrows`, E12): focuses the active tab's pane next to the focused one in
    /// `dir`, if there is one.
    pub(in crate::app) fn move_focus(&mut self, window: &Window, dir: FocusDir) -> Control {
        let area = self.chrome.terminal_rect();
        let next =
            self.tabs.active().and_then(Tab::terminal).and_then(|t| {
                PaneTree::neighbour(&t.tree.layout(area, SEPARATOR_PX), t.focused, dir)
            });
        match next {
            Some(pane) => self.switch_pane(window, pane),
            None => Control::Idle,
        }
    }

    /// Moves the focus of the active tab to its pane `to` (a split, `Alt+arrows`, a sidebar
    /// row): the old pane gets what it gets on a focus loss, the new one what it gets on
    /// activation. Nothing when `to` is the focused pane or not in the active tab.
    pub(in crate::app) fn switch_pane(&mut self, window: &Window, to: PaneId) -> Control {
        let index = self.tabs.active_index();
        let other = self
            .tabs
            .active()
            .and_then(Tab::terminal)
            .is_some_and(|t| t.focused != to && t.tree.contains(to));
        if !other {
            return Control::Idle;
        }
        let left = self.leave_pane(window);
        let was_maximized = self.is_maximized();
        self.tabs.focus(index, to);
        debug!(pane = to.0, "pane focused");
        if was_maximized {
            // The other panes are seen again.
            self.relayout(window, self.client);
        }
        merge(left, self.enter_pane(window))
    }

    fn is_maximized(&self) -> bool {
        let term = self.tabs.active().and_then(Tab::terminal);
        term.is_some_and(TerminalTab::is_maximized)
    }

    /// `ToggleMaximize` (`Alt+Shift+Enter`) or the button of a header (E17): the pane `pane` of
    /// the active tab (`None`: the one with the focus) gets the whole tab and the focus, or goes
    /// back to its place. The others go on behind it with the size they had, so their
    /// applications notice nothing. Nothing happens in a tab of one pane.
    pub(in crate::app) fn toggle_maximize(
        &mut self,
        window: &Window,
        pane: Option<PaneId>,
    ) -> Control {
        let maximize = !self.is_maximized();
        let control = pane.map_or(Control::Idle, |pane| self.switch_pane(window, pane));
        let Some(term) = self.tabs.active_mut().and_then(Tab::terminal_mut) else {
            return control;
        };
        term.set_maximized(maximize);
        debug!(
            maximized = term.is_maximized(),
            "pane maximized or restored"
        );
        self.relayout(window, self.client);
        self.render_visible();
        merge(control, self.redraw())
    }

    /// Before the focused pane of the active tab gives the focus to another pane: the buttons
    /// its application saw pressed are released, then it gets a focus-out report (mode 1004,
    /// when it asked for them and the window has the focus); the keys its translators hold
    /// pending and its composition are forgotten.
    fn leave_pane(&mut self, window: &Window) -> Control {
        let releases = match self.tabs.focused_pane_mut() {
            Some(pane) => leave_state(pane, Instant::now()),
            None => Vec::new(),
        };
        self.chrome.on_terminal_cancel();
        let control = self.apply_pointer(window, releases);
        self.clear_composition();
        self.pane_switch_report(false);
        control
    }

    /// The focused pane of the active tab just got the focus from another pane: its bell and
    /// its agent's Done are seen (cleared), it gets a focus-in report (as in
    /// [`Terminal::leave_pane`]) and shows its title, and every pane is rendered again (the old
    /// one may have lost a composition).
    fn enter_pane(&mut self, window: &Window) -> Control {
        if let Some(pane) = self.tabs.focused_pane_mut() {
            enter_state(pane, Instant::now());
        }
        self.pane_switch_report(true);
        self.render_visible();
        self.show_title(window);
        self.redraw()
    }

    /// `CloseTab` (`Ctrl+Shift+W`, E12): closes the focused pane of the active tab. A tab's last
    /// pane (or a view) closes the tab, and the last tab the window.
    pub(in crate::app) fn close_focused_pane(&mut self, window: &Window) -> Control {
        let target = self.tabs.active().and_then(|t| {
            let term = t.terminal().filter(|term| term.panes.len() > 1)?;
            Some((t.id, term.focused))
        });
        match target {
            Some((tab, pane)) => self.close_pane(window, tab, pane),
            None => self.close_active_tab(window),
        }
    }

    /// Closes the pane `pane` of the tab `tab` and its session: its sibling takes its place
    /// and, if it had the focus, the focus. A tab's last pane closes the tab (see
    /// [`Terminal::remove_tab`]).
    pub(in crate::app) fn close_pane(
        &mut self,
        window: &Window,
        tab: TabId,
        pane: PaneId,
    ) -> Control {
        let active = self.tabs.active().is_some_and(|t| t.id == tab);
        if active && self.tabs.focused_pane().is_some_and(|p| p.id == pane) {
            self.clear_composition();
        }
        let Some(taken) = take_pane(&mut self.tabs, &mut self.chrome, tab, pane) else {
            return self.remove_tab(window, tab);
        };
        if let Some(session) = taken.session {
            self.close_session(session);
        }
        let panes = self.tabs.get(tab).map_or(0, |t| t.panes().len());
        info!(tab = tab.0, pane = pane.0, panes, "pane closed");
        if self.closing {
            return Control::Idle;
        }
        // The sibling grows into the room.
        self.relayout(window, self.client);
        if !active {
            // Its sidebar row is gone.
            return self.redraw();
        }
        if taken.refocused {
            return self.enter_pane(window);
        }
        self.render_visible();
        self.redraw()
    }
}
