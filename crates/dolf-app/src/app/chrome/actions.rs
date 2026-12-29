//! What the chrome shows of the app, and what its buttons do to it.

use std::time::Instant;

use dolf_render::LogoId;
use dolf_ui::{
    AGENTS, ChromeState, RowStatus, SessionRow, SidebarView, TabKind, TabView, display_title,
};
use dolf_window::{Control, Window};
use tracing::debug;

use super::press::Action;
use crate::app::agents::Activity;
use crate::app::fields::{FieldId, Focus};
use crate::app::tabs::{TabContent, Tabs};
use crate::app::views;
use crate::app::{Terminal, merge};

/// The sidebar's session rows: one per pane of every terminal tab (in the tree's reading
/// order), with the tab's index among all the tabs and the pane (what a click on the row
/// activates), its folder as the group, and the logo and status of the agent running in it
/// (`phase` is the spinner's). Views have no row.
pub(crate) fn session_rows(tabs: &Tabs, now: Instant, phase: u8) -> Vec<SessionRow> {
    tabs.iter()
        .enumerate()
        .filter_map(|(i, tab)| tab.terminal().map(|term| (i, term)))
        .flat_map(|(i, term)| {
            term.tree
                .leaves()
                .into_iter()
                .filter_map(|id| term.pane(id))
                .map(move |pane| SessionRow {
                    tab: i,
                    pane: pane.id,
                    focused: pane.id == term.focused,
                    title: views::pane_label(pane).to_owned(),
                    logo: agent_logo(pane.agent.agent()),
                    group: pane.folder.clone(),
                    age: now.saturating_duration_since(pane.changed_at),
                    status: match pane.agent.activity() {
                        Activity::Idle => RowStatus::None,
                        Activity::Working => RowStatus::Working { phase },
                        Activity::Done => RowStatus::Done,
                        Activity::Waiting => RowStatus::Waiting,
                    },
                })
        })
        .collect()
}

/// The logo of the agent at `agent` in [`AGENTS`], or the terminal's without one.
pub(crate) fn agent_logo(agent: Option<usize>) -> LogoId {
    agent
        .and_then(|i| AGENTS.get(i))
        .map_or(LogoId::Terminal, |&(_, logo)| logo)
}

impl Terminal {
    /// What the chrome draws now, rebuilt from the tabs (the sidebar ages are measured now, E6).
    pub(in crate::app) fn chrome_state(&self) -> ChromeState {
        let tabs = self
            .tabs
            .iter()
            .map(|tab| {
                // The focused pane's agent logo, without its status; its title without the
                // status symbols.
                let agent = tab.focused_pane().and_then(|t| t.agent.agent());
                TabView {
                    title: display_title(views::tab_label(tab), agent.is_some()).to_owned(),
                    logo: agent_logo(agent),
                    bell: tab.bell(),
                    kind: match tab.content {
                        TabContent::Terminal(_) => TabKind::Terminal,
                        TabContent::NewSession(_) => TabKind::NewSession,
                        TabContent::Usage(_) => TabKind::Usage,
                    },
                }
            })
            .collect();
        let mut rows = session_rows(&self.tabs, Instant::now(), self.spinner_phase());
        let filter = self.row_filter().apply(&mut rows);
        ChromeState {
            tabs,
            active: self.tabs.active_index(),
            dragged_x: self.dragged_tab_x(),
            sidebar_open: self.chrome.sidebar_open,
            maximized: self.chrome.maximized,
            focused: self.focused,
            hover: self.chrome.hover,
            pressed: self.chrome.pressed_hit(),
            sidebar: SidebarView {
                rows,
                agents: self.chrome.meter_logos.clone(),
                filter,
            },
            usage_active: self
                .tabs
                .active()
                .is_some_and(|tab| matches!(tab.content, TabContent::Usage(_))),
        }
    }

    /// Carries out a click on the chrome.
    pub(in crate::app) fn run_chrome_action(&mut self, window: &Window, action: Action) -> Control {
        debug!(?action, "chrome click");
        let keeps_focus = match action {
            Action::ToggleSidebar => self.focused_field() != Some(FieldId::Sidebar),
            Action::Filter(_) => true,
            _ => false,
        };
        if !keeps_focus {
            // The keys go to the tab the click shows, or leave the sidebar with it.
            self.set_focus(Focus::Content);
        }
        match action {
            Action::Activate { tab, pane } => self.show_pane(window, tab, pane),
            Action::Close(index) => self.close_tab_at(window, index),
            Action::NewTab => self.open_new_session(window),
            Action::ChooseFolder => self.open_session_in_folder(window),
            Action::Usage => self.open_usage(window),
            Action::Filter(status) => self.set_status_filter(status),
            Action::ToggleSidebar => {
                self.chrome.sidebar_open = !self.chrome.sidebar_open;
                self.relayout(window, self.client);
                // The pane moved: the hover under the pointer is unknown until it moves.
                self.chrome.hover = None;
                merge(self.refresh(), self.redraw())
            }
        }
    }

    /// Closes the tab at `index`; the last one closes the window.
    fn close_tab_at(&mut self, window: &Window, index: usize) -> Control {
        let Some(id) = self.tabs.iter().nth(index).map(|tab| tab.id) else {
            return Control::Idle;
        };
        if self.tabs.len() <= 1 {
            return self.on_close();
        }
        self.remove_tab(window, id)
    }
}
