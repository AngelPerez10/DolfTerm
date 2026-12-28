//! Asking an agent from New session: what the prompt says travels to it when the user presses
//! Enter or the send button (S28), and never otherwise.

use dolf_ui::{NewSessionHit, OnEnter};
use dolf_window::{Control, Window};

use super::new_session::NewSessionState;
use crate::agent_cli::{AgentStart, FoundAgents};
use crate::app::Terminal;
use crate::app::tabs::{Tab, TabId};
use crate::app::tooltip::TipTarget;

impl NewSessionState {
    /// How to start the chosen agent with the prompt; `None` if it cannot be from here, or if the
    /// IME still composes a part of the prompt.
    pub(super) fn agent_start(&self, found: &FoundAgents) -> Option<AgentStart> {
        if self.prompt.composition().is_some() {
            return None;
        }
        let (_, agent, logo) = self.chosen(found)?;
        found.startable.contains(&logo).then(|| AgentStart {
            agent,
            permissions: self.permissions,
            prompt: self.prompt.text().to_owned(),
        })
    }
}

impl Terminal {
    /// Enter in the New session tab `id`: what its note says.
    pub(super) fn enter_new_session(&mut self, window: &Window, id: TabId) -> Control {
        let Some(view) = self.tabs.by_id(id).and_then(Tab::new_session_mut) else {
            return Control::Idle;
        };
        match view.model(&self.chrome.agents, true).on_enter() {
            OnEnter::CloseMenu => {
                view.menu = None;
                self.redraw()
            }
            OnEnter::OpenTerminal => self.open_terminal_from(window, id, None),
            OnEnter::StartAgent => self.start_agent_from(window, id),
            OnEnter::Nothing => Control::Idle,
        }
    }

    /// Turns the New session tab `id` into a terminal with its agent at work, and the shell after
    /// it. Nothing if the agent cannot be started from here.
    pub(super) fn start_agent_from(&mut self, window: &Window, id: TabId) -> Control {
        let view = self.tabs.get(id).and_then(Tab::new_session);
        match view.and_then(|view| view.agent_start(&self.chrome.agents)) {
            Some(start) => self.open_terminal_from(window, id, Some(start)),
            None => Control::Idle,
        }
    }

    /// The button of the active New session at the client point `at`, if it has a tooltip.
    pub(in crate::app) fn view_tip(&self, at: (i32, i32)) -> Option<TipTarget> {
        let view = self.tabs.active().and_then(Tab::new_session)?;
        let hit = view.hit(self.chrome.to_dip(at.0, at.1));
        (hit == Some(NewSessionHit::Send)).then_some(TipTarget::Send)
    }
}

#[cfg(test)]
mod tests;
