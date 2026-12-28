//! Keys while a view is in front.

use dolf_window::{Control, KeyInput, Window};
use tracing::debug;

use super::new_session::NewSessionState;
use crate::app::tabs::Tab;
use crate::app::{Terminal, merge};
use crate::host::chrome_click_accepted;

/// `VK_RETURN`, `VK_ESCAPE` and `VK_F5`.
pub(super) const VK_RETURN: u16 = 0x0D;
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
    /// Enter: Open terminal.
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

/// The keys that went down while a view was active and are not released yet (modifiers too:
/// `Ctrl` of a `Ctrl+Tab` that left the view). The terminal that becomes active never saw them
/// go down, so their auto-repeats and their releases are dropped: a key-up without its
/// key-down never reaches a shell.
#[derive(Debug, Default)]
pub(crate) struct ViewHeld(Vec<u16>);

impl ViewHeld {
    /// A key-down a view saw. Each virtual key is kept once, so the set is bounded by the keys
    /// of the keyboard.
    pub(crate) fn view_down(&mut self, vk: u16) {
        if !self.0.contains(&vk) {
            self.0.push(vk);
        }
    }

    /// Whether the key went down in a view or a field and is not released yet.
    pub(crate) fn holds(&self, vk: u16) -> bool {
        self.0.contains(&vk)
    }

    /// A key-down arriving at a terminal: `true` if it is the auto-repeat of a key held since
    /// a view (Enter held after Open terminal, Esc held after the view closed, Ctrl of a
    /// `Ctrl+Tab`), which is dropped. A new press is the terminal's own, and so is its release.
    pub(crate) fn terminal_down(&mut self, key: &KeyInput) -> bool {
        if key.repeat {
            return self.0.contains(&key.vk);
        }
        self.0.retain(|&vk| vk != key.vk);
        false
    }

    /// A key-up: `true` if its key went down in a view (it is dropped, once).
    pub(crate) fn up(&mut self, vk: u16) -> bool {
        let before = self.0.len();
        self.0.retain(|&held| held != vk);
        self.0.len() != before
    }
}

impl Terminal {
    /// A key-down while a view is active: the tab shortcuts work, Enter (New session: Open
    /// terminal) and Esc (New session: close the menu, else the tab; Agent usage: close the tab;
    /// never the only tab) act, F5 reads the logs of Agent usage again, and every other key (text, `Ctrl+C`, `Ctrl+V`...) does nothing.
    /// The key's character and release never reach a session, even when the key made a
    /// terminal tab active (Enter, Esc, `Ctrl+Tab`).
    pub(in crate::app) fn on_view_key(&mut self, window: &Window, key: &KeyInput) -> Control {
        self.view_keys.view_down(key.vk);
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
        crate::app::input::consume_active(&mut self.tabs);
        merge(control, self.pending_frame())
    }

    /// Whether a key-up is the release of a key that went down in a view (or arrives while a
    /// view is active): then it is dropped.
    pub(in crate::app) fn view_key_up(&mut self, key: &KeyInput) -> bool {
        let held = self.view_keys.up(key.vk);
        held || !self.tabs.active().is_some_and(Tab::is_terminal)
    }

    /// Enter in New session: Open terminal (S20: only while focused).
    fn view_enter(&mut self, window: &Window) -> Control {
        if !chrome_click_accepted(self.focused) {
            debug!("view key ignored: window not focused");
            return Control::Idle;
        }
        match self.tabs.active() {
            Some(tab) if tab.new_session().is_some() => {
                let id = tab.id;
                self.open_terminal_from(window, id)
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
