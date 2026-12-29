//! Keys and text on their way to the focused session.

use std::time::Instant;

use dolf_session::SessionError;
use dolf_term::{Key, KeyEvent, Scroll, Win32Key, encode_win32_key};
use dolf_ui::{Command, PaneId, shortcut};
use dolf_window::Control;
use dolf_window::{KeyInput, Window};
use tracing::debug;

use super::keyboard::{Encoded, KeyboardEvent, MAX_PENDING_KEYS, chord_consumed};
use crate::app::agents::InputKind;
use crate::app::{Terminal, with_session};

const VK_ESCAPE: u16 = 0x1B;

/// Whether sending `records` first clears the selection and returns to the live screen, as a
/// typed key does: only a key-down that is not a lone modifier or lock key (pressing Ctrl and
/// Shift before Ctrl+Shift+C must keep the selection to copy).
pub(super) fn snaps_to_input(records: &[Win32Key]) -> bool {
    records.iter().any(|r| r.down && !is_modifier(r.vk))
}

/// SHIFT, CONTROL, MENU, PAUSE, CAPITAL, LWIN, RWIN, NUMLOCK, SCROLL and the left/right SHIFT,
/// CONTROL and MENU keys.
fn is_modifier(vk: u16) -> bool {
    matches!(vk, 0x10..=0x14 | 0x5B | 0x5C | 0x90 | 0x91 | 0xA0..=0xA5)
}

/// How many keys `encoded` presses, repeats included and modifiers not.
pub(super) fn pressed_keys(encoded: &Encoded) -> u64 {
    match encoded {
        Encoded::Vt(keys) => keys.len() as u64,
        Encoded::Win32(records) => {
            let pressed = records.iter().filter(|r| r.down && !is_modifier(r.vk));
            pressed.map(|r| u64::from(r.repeat)).sum()
        }
    }
}

/// How many characters `encoded` types: not the control ones, which do not show.
pub(super) fn typed_chars(encoded: &Encoded) -> u64 {
    let char_of = |r: &Win32Key| {
        // Of a character in two units, the first one.
        let shows = r.unicode >= 0x20 && r.unicode != 0x7f && !matches!(r.unicode, 0xdc00..=0xdfff);
        if r.down && shows {
            u64::from(r.repeat)
        } else {
            0
        }
    };
    match encoded {
        Encoded::Vt(keys) => {
            let types = |k: &&KeyEvent| matches!(k.key, Key::Char(_)) && !k.mods.ctrl;
            keys.iter().filter(types).count() as u64
        }
        Encoded::Win32(records) => records.iter().map(char_of).sum(),
    }
}

impl Terminal {
    /// The terminal's keyboard mode and whether it has a selection; VT without a session.
    pub(super) fn keyboard_state(&self) -> (bool, bool) {
        self.with_terminal(|t| (t.win32_input_mode(), t.has_selection()))
            .unwrap_or((false, false))
    }

    /// Translates `event` with the active tab's keyboard; nothing without a tab.
    pub(super) fn translate(&mut self, win32: bool, event: KeyboardEvent<'_>) -> Encoded {
        match self.tabs.focused_pane_mut() {
            Some(tab) => tab.keyboard.translate(win32, event),
            None => Encoded::Vt(Vec::new()),
        }
    }

    /// A key-down: a shortcut runs first, in both keyboard modes; any other key goes to the
    /// session. The characters of the key are of whoever gets it here (see `text_gate`).
    pub(in crate::app) fn on_key(&mut self, window: &Window, key: &KeyInput) -> Control {
        self.needs_frame |= self.tooltip.cancel();
        self.text_gate.key_down(key, self.key_target());
        if key.vk == VK_ESCAPE && (self.end_pane_drag(window) || self.cancel_tab_drag()) {
            // Nor its auto-repeats, nor its release, reach the shell or the view.
            self.held_keys.elsewhere_down(key.vk);
            self.text_gate.spend();
            return self.pending_frame();
        }
        if let Some(control) = self.on_field_key(window, key) {
            return control;
        }
        if !self.terminal_active() {
            return self.on_view_key(window, key);
        }
        let pane = self.focused_pane_id();
        if pane.is_some_and(|pane| self.held_keys.pane_down(key, pane)) {
            // A key held since another place (Enter that opened this terminal or ended the shell
            // of another pane, Esc that went back to it, Ctrl of a Ctrl+Tab): its auto-repeat, and
            // the repeat's character, never reach the shell.
            self.text_gate.spend();
            return self.pending_frame();
        }
        let pane = self.tabs.focused_pane_mut();
        if pane.is_some_and(|pane| pane.is_launch_again(key, Instant::now())) {
            // Nor its auto-repeats, nor its release.
            self.held_keys.elsewhere_down(key.vk);
            self.text_gate.spend();
            return self.pending_frame();
        }
        let typed = self.metrics.is_some().then(Instant::now);
        let (win32, selected) = self.keyboard_state();
        if let Some(tab) = self.tabs.focused_pane_mut() {
            tab.keyboard.set_mode(win32);
        }
        let panes = self.tabs.active().map_or(1, |tab| tab.panes().len());
        if let Some(command) = shortcut(key, selected, panes) {
            self.text_gate.spend();
            return self.run_command(window, command);
        }
        if chord_consumed(key, panes) {
            // An auto-repeated tab or pane shortcut does nothing (S19) but never reaches the
            // PTY.
            self.text_gate.spend();
            return self.pending_frame();
        }
        self.note_input(InputKind::Key);
        let encoded = self.translate(win32, KeyboardEvent::Down(key));
        self.send_encoded(encoded, typed);
        self.pending_frame()
    }

    /// A key-up: sent only in win32-input-mode.
    pub(in crate::app) fn on_key_up(&mut self, key: &KeyInput) -> Control {
        self.text_gate.key_up();
        let pane = self.focused_pane_id();
        if self.held_keys.up(key.vk, pane) || !self.terminal_active() {
            return self.pending_frame();
        }
        let (win32, _) = self.keyboard_state();
        let encoded = self.translate(win32, KeyboardEvent::Up(key));
        self.send_encoded(encoded, None);
        self.pending_frame()
    }

    /// A character from the window: it goes where its key-down went, or nowhere.
    pub(in crate::app) fn on_text(&mut self, ch: char) -> Control {
        if !self.text_gate.admits(ch, self.key_target()) {
            return self.pending_frame();
        }
        if let Some(control) = self.on_field_text(ch) {
            return control;
        }
        if !self.terminal_active() {
            // Text typed in a view goes nowhere but to its fields.
            return self.pending_frame();
        }
        let typed = self.metrics.is_some().then(Instant::now);
        self.note_input(InputKind::Key);
        let (win32, _) = self.keyboard_state();
        let encoded = self.translate(win32, KeyboardEvent::Text(ch));
        self.send_encoded(encoded, typed);
        self.pending_frame()
    }

    /// Sends what a keyboard event produced.
    pub(super) fn send_encoded(&mut self, encoded: Encoded, typed: Option<Instant>) {
        if let Some(pane) = self.tabs.focused_pane_mut() {
            pane.typed = pane.typed.saturating_add(typed_chars(&encoded));
            pane.keys = pane.keys.saturating_add(pressed_keys(&encoded));
        }
        match encoded {
            Encoded::Vt(keys) => {
                for key in keys {
                    if !self.send_key(key, typed) {
                        break;
                    }
                }
            }
            Encoded::Win32(records) => self.send_records(&records, typed),
        }
    }

    /// Writes win32-input-mode key records (`encode_win32_key`) to the session.
    fn send_records(&mut self, records: &[Win32Key], typed: Option<Instant>) {
        if records.is_empty() {
            return;
        }
        // A lone modifier echoes nothing, so only keys that reach the application are timed.
        let input = snaps_to_input(records);
        if input {
            self.snap_to_input();
        }
        let bytes: Vec<u8> = records.iter().flat_map(encode_win32_key).collect();
        match with_session(&self.shared, self.session(), |s| s.write(bytes)) {
            Some(Ok(())) => {
                if let Some(pane) = self.tabs.focused_pane_mut() {
                    pane.agent.sent_records(records);
                }
                if let (true, Some(metrics), Some(at)) = (input, self.metrics.as_mut(), typed) {
                    metrics.on_key(at);
                }
            }
            Some(Err(SessionError::InputBackpressure)) => {
                debug!(records = records.len(), "input queue full; keys dropped");
            }
            Some(Err(err)) => debug!(error = %err, "keys not sent"),
            None => debug!("keys dropped: no session"),
        }
    }

    /// Sends `key` to the active tab's session (or keeps it until the session starts). A key
    /// typed at `typed` and sent at once is timed for `--metrics-dir`. A key for the session
    /// first clears the selection and brings the view back to the live screen. `false` if the
    /// key was dropped.
    pub(in crate::app) fn send_key(&mut self, key: KeyEvent, typed: Option<Instant>) -> bool {
        let Some(tab) = self.tabs.focused_pane_mut() else {
            return false;
        };
        if tab.session.is_none() {
            if tab.pending_keys.len() < MAX_PENDING_KEYS {
                tab.pending_keys.push(key);
                return true;
            }
            debug!("key dropped: the session has not started yet");
            return false;
        }
        self.snap_to_input();
        match with_session(&self.shared, self.session(), |s| s.send_key(&key)) {
            Some(Err(SessionError::InputBackpressure)) => {
                debug!("input queue full; key dropped");
                false
            }
            Some(Err(err @ SessionError::Spawn(_))) => {
                debug!(error = %err, "key not sent");
                false
            }
            Some(Ok(())) => {
                if let Some(pane) = self.tabs.focused_pane_mut() {
                    pane.agent.sent_key(&key);
                }
                if let (Some(metrics), Some(at)) = (self.metrics.as_mut(), typed) {
                    metrics.on_key(at);
                }
                true
            }
            Some(Err(SessionError::Closed)) | None => false,
        }
    }

    /// Before input reaches the application (a key or a paste): clears the selection and
    /// scrolls the view back to the live screen, redrawing if either was visible.
    pub(super) fn snap_to_input(&mut self) {
        let changed = self.with_terminal(|t| {
            let shown = t.has_selection() || t.display_offset() != 0;
            t.clear_selection();
            if t.display_offset() != 0 {
                t.scroll(Scroll::Bottom);
            }
            shown
        });
        if changed == Some(true) {
            self.refresh();
        }
    }

    /// Runs a keyboard shortcut.
    pub(in crate::app) fn run_command(&mut self, window: &Window, command: Command) -> Control {
        match command {
            Command::Find => self.open_search(window),
            Command::Copy => self.copy(window, true),
            Command::Paste => self.paste(window),
            Command::Scroll(scroll) => {
                if self.with_terminal(|t| t.scroll(scroll)).is_some() {
                    self.refresh()
                } else {
                    Control::Idle
                }
            }
            Command::NewTab
            | Command::CloseTab
            | Command::NextTab
            | Command::PrevTab
            | Command::SplitAuto
            | Command::SplitDown
            | Command::SplitRight
            | Command::FocusPane(_)
            | Command::ToggleMaximize => self.run_tab_command(window, command),
        }
    }

    /// Sends `key` (the wheel on an alternate screen) to the session of the unfocused pane
    /// `pane`; `false` if it was dropped. Unlike `send_key` it neither snaps the view to the
    /// input nor queues the key while the session starts (it drops it): only the wheel of an
    /// alternate screen, which has no scrollback to snap, comes here.
    pub(super) fn send_pane_key(&self, pane: PaneId, key: KeyEvent) -> bool {
        match with_session(&self.shared, self.pane_session(pane), |s| s.send_key(&key)) {
            Some(Ok(())) => true,
            Some(Err(err)) => {
                debug!(error = %err, "key not sent");
                false
            }
            None => false,
        }
    }
}
