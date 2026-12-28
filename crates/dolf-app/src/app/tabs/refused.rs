//! An agent that could not be started from New session.

use dolf_session::SessionError;
use dolf_ui::{PaneId, Problem};
use dolf_window::{Control, Window};
use tracing::warn;

use super::tab::TabContent;
use crate::app::{StartError, Terminal};

impl Terminal {
    /// The start of `pane` failed with `err`. If it was an agent's, its tab is again the New
    /// session it was, with what the user wrote and why it did not start: no shell takes its place,
    /// which would get what is typed for the agent. `None` if no agent was asked for.
    pub(super) fn take_back(
        &mut self,
        window: &Window,
        pane: PaneId,
        err: &StartError,
    ) -> Option<Control> {
        if matches!(err, StartError::Session(SessionError::Closed)) {
            // The window is closing.
            return None;
        }
        let tab = self.tabs.tab_of(pane)?;
        let mut view = *self.tabs.pane_mut(tab, pane)?.asked.take()?;
        warn!(tab = tab.0, pane = pane.0, error = %err, "agent not started");
        view.problem = Some(match err {
            StartError::AgentFolder => Problem::Folder,
            _ => Problem::Agent,
        });
        let content = TabContent::NewSession(view);
        if self.tabs.get(tab).is_some_and(|tab| tab.panes().len() > 1) {
            // Split meanwhile: the other panes stay, and the view goes to a tab of its own.
            if self.tabs.new_view(content).is_none() {
                warn!("no room for the view: what the user wrote is lost");
            }
            return Some(self.close_pane(window, tab, pane));
        }
        let active = self.tabs.active().is_some_and(|other| other.id == tab);
        if active {
            // Nobody has the buttons that the pane saw pressed: it has no session.
            let _ = self.leave_active(window);
        }
        self.tabs.by_id(tab)?.content = content;
        Some(if active {
            self.enter_active(window)
        } else {
            self.relayout(window, self.client);
            self.redraw()
        })
    }
}
