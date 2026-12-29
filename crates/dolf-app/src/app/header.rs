//! The headers of the panes that are seen (E17): what each one says, and what its buttons do.

use dolf_ui::{
    HeaderButton, HeaderMode, HeaderPart, NoSplit, PaneHeader, PaneId, SplitDir, agent_label,
    header_button, header_hit,
};
use dolf_window::{ChromeRegions, Control, Window};
use tracing::debug;

use super::fields::Focus;
use super::tabs::{Pane, Tab, TerminalTab};
use super::{Terminal, chrome};

impl Terminal {
    /// The headers of the active tab, in reading order; none in a view.
    pub(super) fn pane_headers(&self) -> Vec<PaneHeader> {
        let Some(term) = self.tabs.active().and_then(Tab::terminal) else {
            return Vec::new();
        };
        let panes = term.visible();
        panes.map(|pane| self.pane_header(term, pane)).collect()
    }

    /// The header of the pane `pane` of the active tab, if it is seen.
    pub(super) fn header_of(&self, pane: PaneId) -> Option<PaneHeader> {
        let term = self.tabs.active().and_then(Tab::terminal)?;
        let pane = term.visible().find(|seen| seen.id == pane)?;
        Some(self.pane_header(term, pane))
    }

    fn pane_header(&self, term: &TerminalTab, pane: &Pane) -> PaneHeader {
        let mode = header_mode(term);
        let cell = self.metrics().filter(|_| mode != HeaderMode::Maximized);
        let area = self.chrome.terminal_rect();
        let no_split = |dir| match cell {
            Some(cell) => term.no_split(pane.id, dir, area, cell, self.dpi),
            None => Some(NoSplit::NoRoom),
        };
        let agent = pane.agent.agent();
        let logo = chrome::agent_logo(agent);
        PaneHeader {
            pane: pane.id,
            rect: self.chrome.rect_to_dip(pane.header),
            logo,
            name: match agent {
                Some(_) => agent_label(logo).to_owned(),
                None => pane.shell_name.clone(),
            },
            project: self.project_view(pane),
            focused: pane.id == term.focused,
            mode,
            right: no_split(SplitDir::Right),
            down: no_split(SplitDir::Down),
            hover: match self.moving_pane() {
                Some(moving) => (moving == pane.id).then_some(HeaderPart::Free),
                None => self.header.over(pane.id),
            },
        }
    }

    /// What of the header of the pane `pane` is under the client point `at`.
    pub(super) fn header_part(&self, pane: PaneId, at: (i32, i32)) -> Option<HeaderPart> {
        let term = self.tabs.active().and_then(Tab::terminal)?;
        let rect = self.chrome.rect_to_dip(term.pane(pane)?.header);
        header_hit(rect, header_mode(term), self.chrome.to_dip(at.0, at.1))
    }

    /// The headers are over the text area for the cursor of the window, and all of it is while a
    /// pane is moved.
    pub(super) fn header_regions(&self, regions: &mut ChromeRegions) {
        if self.moving_pane().is_some() {
            regions.over_text.push(self.chrome.terminal_rect());
        } else if let Some(term) = self.tabs.active().and_then(Tab::terminal) {
            let headers = term.visible().map(|pane| pane.header);
            regions.over_text.extend(headers);
        }
    }

    /// Carries out a click on `button` of the header of the pane `pane`, whether it has the focus
    /// or not; nothing if the button is gone, or disabled, since it was pressed.
    pub(super) fn run_header_button(
        &mut self,
        window: &Window,
        pane: PaneId,
        button: HeaderButton,
    ) -> Control {
        let possible = self
            .header_of(pane)
            .is_some_and(|h| h.enabled(button) && header_button(h.rect, h.mode, button).is_some());
        let tab = self.tabs.active().map(|tab| tab.id);
        let Some(tab) = tab.filter(|_| possible) else {
            return self.pending_frame();
        };
        debug!(pane = pane.0, ?button, "pane button");
        // The keys go to the pane, not to a field over it.
        self.set_focus(Focus::Content);
        match button {
            HeaderButton::SplitRight => self.split_pane(window, Some(pane), Some(SplitDir::Right)),
            HeaderButton::SplitDown => self.split_pane(window, Some(pane), Some(SplitDir::Down)),
            HeaderButton::Maximize => self.toggle_maximize(window, Some(pane)),
            HeaderButton::Close => self.close_pane(window, tab, pane),
        }
    }
}

fn header_mode(term: &TerminalTab) -> HeaderMode {
    if term.is_maximized() {
        HeaderMode::Maximized
    } else if term.panes.len() > 1 {
        HeaderMode::Split
    } else {
        HeaderMode::Single
    }
}
