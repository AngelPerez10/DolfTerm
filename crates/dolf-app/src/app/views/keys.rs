//! Keys while a view is in front.

use dolf_window::{Control, KeyInput, Window};
use tracing::debug;

use super::new_session::NewSessionState;
use crate::app::tabs::Tab;
use crate::app::{Terminal, merge};
use crate::host::chrome_click_accepted;

/// `VK_RETURN`, `VK_ESCAPE` and `VK_F5`.
pub(in crate::app) const VK_RETURN: u16 = 0x0D;
pub(super) const VK_ESCAPE: u16 = 0x1B;
const VK_F5: u16 = 0x74;

/// What Esc does in New session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Escape {
    /// The agent menu was open, and is closed now.
    MenuClosed,
    /// The tab is to be closed.
    CloseTab,
    /// Nothing: the view is the only tab, and Esc dismisses a view, it never quits the app
    /// (the tab's × and `Ctrl+Shift+W` still close it, and with it the window).
    Stay,
}

/// What Esc (the key, or Agent usage's "esc" chip) does in a view with `tabs` tabs open:
/// New session's open agent menu (`view`) closes first; then the tab closes, unless it is the
/// only one.
pub(crate) fn view_escape_of(view: Option<&mut NewSessionState>, tabs: usize) -> Escape {
    match view.map(NewSessionState::on_escape) {
        Some(Escape::MenuClosed) => Escape::MenuClosed,
        _ if tabs <= 1 => Escape::Stay,
        _ => Escape::CloseTab,
    }
}

/// What a key-down does in a view (besides the tab shortcuts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewKey {
    /// Enter: Open terminal, or start the agent.
    Enter,
    /// Esc: close the menu, else the tab.
    Escape,
    /// F5: Agent usage reads the logs again.
    Refresh,
}

/// The view action of `key`: only a first press (not an auto-repeat) of Enter, Esc or F5 without
/// `Ctrl`, `Alt` or `AltGr`. Holding the key never repeats the action.
pub(crate) fn view_key(key: &KeyInput) -> Option<ViewKey> {
    let m = key.mods;
    if m.ctrl || m.alt || m.alt_gr || key.repeat {
        return None;
    }
    match key.vk {
        VK_RETURN => Some(ViewKey::Enter),
        VK_ESCAPE => Some(ViewKey::Escape),
        VK_F5 => Some(ViewKey::Refresh),
        _ => None,
    }
}

impl Terminal {
    /// A key-down while a view is active: the tab shortcuts work, Enter (New session: Open
    /// terminal, or start the agent) and Esc (New session: close the menu, else the tab; Agent
    /// usage: close the tab; never the only tab) act, F5 reads the logs of Agent usage again, and
    /// every other key (text, `Ctrl+C`, `Ctrl+V`...) does nothing.
    /// The key's character and release never reach a session, even when the key made a
    /// terminal tab active (Enter, Esc, `Ctrl+Tab`).
    pub(in crate::app) fn on_view_key(&mut self, window: &Window, key: &KeyInput) -> Control {
        self.held_keys.elsewhere_down(key.vk);
        let control = if let Some(command) = dolf_ui::shortcut(key, false, 1) {
            match command {
                dolf_ui::Command::NewTab
                | dolf_ui::Command::CloseTab
                | dolf_ui::Command::NextTab
                | dolf_ui::Command::PrevTab => self.run_tab_command(window, command),
                // Nothing to copy, paste, scroll, search or split in a view.
                dolf_ui::Command::Copy
                | dolf_ui::Command::Find
                | dolf_ui::Command::Paste
                | dolf_ui::Command::Scroll(_)
                | dolf_ui::Command::SplitAuto
                | dolf_ui::Command::SplitDown
                | dolf_ui::Command::SplitRight
                | dolf_ui::Command::FocusPane(_) => Control::Idle,
            }
        } else {
            match view_key(key) {
                Some(ViewKey::Enter) => self.view_enter(window),
                Some(ViewKey::Escape) => self.view_escape(window),
                Some(ViewKey::Refresh) => {
                    self.refresh_usage();
                    Control::Idle
                }
                None => Control::Idle,
            }
        };
        merge(control, self.pending_frame())
    }

    /// Whether a key-up is the release of a key that went down in a view or in another pane (or
    /// arrives while a view is active): then it is dropped.
    pub(in crate::app) fn view_key_up(&mut self, key: &KeyInput) -> bool {
        let pane = self.tabs.active().and_then(Tab::focused_pane_id);
        let held = self.held_keys.up(key.vk, pane);
        held || !self.tabs.active().is_some_and(Tab::is_terminal)
    }

    /// Enter in New session (S20: only while focused).
    fn view_enter(&mut self, window: &Window) -> Control {
        if !chrome_click_accepted(self.focused) {
            debug!("view key ignored: window not focused");
            return Control::Idle;
        }
        match self.tabs.active() {
            Some(tab) if tab.new_session().is_some() => {
                let id = tab.id;
                self.enter_new_session(window, id)
            }
            _ => Control::Idle,
        }
    }

    /// Esc in a view: closes New session's agent menu, else the tab (S20: only while focused).
    fn view_escape(&mut self, window: &Window) -> Control {
        if !chrome_click_accepted(self.focused) {
            debug!("view key ignored: window not focused");
            return Control::Idle;
        }
        let tabs = self.tabs.len();
        let escape = match self.tabs.active_mut() {
            Some(tab) => view_escape_of(tab.new_session_mut(), tabs),
            None => return Control::Idle,
        };
        self.apply_escape(window, escape)
    }

    /// Carries out what Esc decided.
    pub(super) fn apply_escape(&mut self, window: &Window, escape: Escape) -> Control {
        match escape {
            Escape::MenuClosed => self.redraw(),
            Escape::CloseTab => self.close_active_tab(window),
            Escape::Stay => {
                debug!("view escape ignored: it is the only tab");
                Control::Idle
            }
        }
    }
}
