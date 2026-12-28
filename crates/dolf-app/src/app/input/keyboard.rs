//! What a key message means: shortcuts, pending keys and the text that follows them.

use dolf_term::{KeyEvent, Win32Key};
use dolf_ui::{Command, KeyTranslator, Win32KeyTranslator, pane_chord, tab_chord};
use dolf_window::KeyInput;
use tracing::info;

use crate::app::tabs::Tabs;

/// Keys typed before the session runs are kept, up to this many.
pub(super) const MAX_PENDING_KEYS: usize = 4096;

/// What a keyboard event sends to the session, in the keyboard mode of that event.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::app) enum Encoded {
    /// Key events, encoded by the session with the terminal's input modes.
    Vt(Vec<KeyEvent>),
    /// win32-input-mode key records.
    Win32(Vec<Win32Key>),
}

/// A keyboard event that may send keys (shortcuts are handled before).
#[derive(Debug, Clone, Copy)]
pub(in crate::app) enum KeyboardEvent<'a> {
    Down(&'a KeyInput),
    Up(&'a KeyInput),
    Text(char),
    /// Text the IME confirmed; it takes the text path of the mode, as if typed.
    Commit(&'a str),
}

/// Both key translators and the keyboard mode of the last event.
///
/// The mode is the terminal's `win32_input_mode()` at each event (only the session's output
/// changes it, security rule S12); when it changes, both translators are reset so that no
/// pending swallow of one mode applies to the other.
#[derive(Debug, Default)]
pub(in crate::app) struct Keyboard {
    vt: KeyTranslator,
    win32: Win32KeyTranslator,
    win32_mode: bool,
}

impl Keyboard {
    /// Translates `event` with the translator of the mode `win32`.
    pub(in crate::app) fn translate(&mut self, win32: bool, event: KeyboardEvent<'_>) -> Encoded {
        self.set_mode(win32);
        if win32 {
            let t = &mut self.win32;
            Encoded::Win32(match event {
                KeyboardEvent::Down(k) => t.on_key_down(k),
                KeyboardEvent::Up(k) => t.on_key_up(k),
                KeyboardEvent::Text(ch) => t.on_text(ch),
                KeyboardEvent::Commit(text) => {
                    // Committed text is never the character of a key-down already sent, so a
                    // pending drop must not swallow it.
                    t.reset();
                    text.chars().flat_map(|ch| t.on_text(ch)).collect()
                }
            })
        } else {
            let t = &mut self.vt;
            Encoded::Vt(match event {
                KeyboardEvent::Down(k) => t.on_key(k).into_iter().collect(),
                // The VT encodings have no key releases.
                KeyboardEvent::Up(_) => Vec::new(),
                KeyboardEvent::Text(ch) => t.on_text(ch).into_iter().collect(),
                KeyboardEvent::Commit(text) => {
                    t.reset();
                    text.chars().filter_map(|ch| t.on_text(ch)).collect()
                }
            })
        }
    }

    /// Follows the terminal's keyboard mode, resetting both translators when it changes.
    pub(super) fn set_mode(&mut self, win32: bool) {
        if win32 != self.win32_mode {
            info!(win32, "keyboard mode changed");
            self.win32_mode = win32;
            self.vt.reset();
            self.win32.reset();
        }
    }

    /// The current key-down ran a shortcut: neither translator sends its character.
    pub(super) fn consumed(&mut self) {
        self.vt.consumed();
        self.win32.consumed();
    }

    /// Clears what both translators keep pending (on focus loss).
    pub(in crate::app) fn reset(&mut self) {
        self.vt.reset();
        self.win32.reset();
    }
}

/// Marks the current key-down as consumed in the keyboard of the active tab of `tabs`. A
/// shortcut calls it before and after its command: a tab command may activate another tab,
/// whose keyboard then gets the shortcut's `WM_CHAR` (0x14 for Ctrl+Shift+T).
pub(in crate::app) fn consume_active(tabs: &mut Tabs) {
    if let Some(tab) = tabs.focused_pane_mut() {
        tab.keyboard.consumed();
    }
}

/// Whether a key-down that is no shortcut ([`shortcut`] gave none) is still the UI's, so it never
/// reaches the shell: an auto-repeated tab chord or pane split chord, and an auto-repeated
/// `Alt+arrow` in a tab of `panes > 1` panes (with one pane, `Alt+arrows` belong to the shell).
pub(super) fn chord_consumed(key: &KeyInput, panes: usize) -> bool {
    tab_chord(key).is_some()
        || pane_chord(key).is_some_and(|c| panes > 1 || !matches!(c, Command::FocusPane(_)))
}

#[cfg(test)]
mod tests {
    use super::{Encoded, Keyboard, KeyboardEvent, consume_active};
    use crate::app::input::typing::snaps_to_input;
    use crate::app::tabs::Tabs;
    use dolf_term::{ENHANCED_KEY, Key, KeyEvent, LEFT_CTRL_PRESSED, Modifiers, Win32Key};
    use dolf_window::{KeyInput, KeyMods};

    fn key(vk: u16, unicode: Option<char>, extended: bool) -> KeyInput {
        KeyInput {
            vk,
            scan: 0x1C,
            mods: KeyMods::default(),
            repeat: false,
            base_char: None,
            extended,
            control: 0,
            unicode,
        }
    }

    fn ctrl_a() -> KeyInput {
        KeyInput {
            vk: 0x41,
            scan: 0x1E,
            mods: KeyMods {
                ctrl: true,
                ..KeyMods::default()
            },
            repeat: false,
            base_char: Some('a'),
            extended: false,
            control: LEFT_CTRL_PRESSED,
            unicode: Some('\u{1}'),
        }
    }

    fn text(ch: char) -> KeyEvent {
        KeyEvent {
            key: Key::Char(ch),
            mods: Modifiers::default(),
            vk: 0,
            scan: 0,
        }
    }

    #[test]
    fn keyboard_mode_is_chosen_per_event() {
        let mut kb = Keyboard::default();
        // Keypad Enter (extended): a plain Enter outside win32-input-mode...
        let enter = key(0x0D, Some('\r'), true);
        let Encoded::Vt(keys) = kb.translate(false, KeyboardEvent::Down(&enter)) else {
            panic!("VT mode must use the VT translator");
        };
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].key, Key::Enter);
        // ...and a record with ENHANCED_KEY in it, decided by the mode of this event.
        let Encoded::Win32(records) = kb.translate(true, KeyboardEvent::Down(&enter)) else {
            panic!("win32 mode must use the win32 translator");
        };
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].vk, 0x0D);
        assert_eq!(records[0].unicode, u16::from(b'\r'));
        assert!(records[0].down);
        assert_ne!(records[0].control & ENHANCED_KEY, 0);
        assert_eq!(
            kb.translate(true, KeyboardEvent::Text('\r')),
            Encoded::Win32(Vec::new())
        );
        let Encoded::Win32(up) = kb.translate(true, KeyboardEvent::Up(&enter)) else {
            panic!("win32 key-up");
        };
        assert_eq!(up.len(), 1);
        assert!(!up[0].down);
        // Key-ups are not sent in VT mode.
        assert_eq!(
            kb.translate(false, KeyboardEvent::Up(&enter)),
            Encoded::Vt(Vec::new())
        );
    }

    #[test]
    fn a_mode_change_resets_both_translators() {
        let mut kb = Keyboard::default();
        // Ctrl+A in VT mode swallows the next character...
        let Encoded::Vt(keys) = kb.translate(false, KeyboardEvent::Down(&ctrl_a())) else {
            panic!("VT");
        };
        assert_eq!(keys.len(), 1);
        // ...unless the mode changed in between, which resets the pending swallow.
        let _ = kb.translate(true, KeyboardEvent::Text('x'));
        assert_eq!(
            kb.translate(false, KeyboardEvent::Text('b')),
            Encoded::Vt(vec![text('b')])
        );
        // Without a mode change the swallow stands.
        let _ = kb.translate(false, KeyboardEvent::Down(&ctrl_a()));
        assert_eq!(
            kb.translate(false, KeyboardEvent::Text('\u{1}')),
            Encoded::Vt(Vec::new())
        );
    }

    #[test]
    fn a_shortcut_is_consumed_in_both_translators() {
        let mut kb = Keyboard::default();
        kb.consumed();
        assert_eq!(
            kb.translate(false, KeyboardEvent::Text('\u{3}')),
            Encoded::Vt(Vec::new())
        );
        let mut kb = Keyboard::default();
        kb.consumed();
        assert_eq!(
            kb.translate(true, KeyboardEvent::Text('\u{3}')),
            Encoded::Win32(Vec::new())
        );
    }

    #[test]
    fn a_tab_shortcut_char_reaches_neither_tab() {
        let grid = dolf_term::GridSize::new(80, 24);
        for win32 in [false, true] {
            let mut tabs = Tabs::default();
            let _ = tabs.new_tab(grid);
            let _ = tabs.new_tab(grid);
            // Ctrl+Shift+T on the first tab: consumed there, then the command activates the
            // second tab, which gets the key's WM_CHAR 0x14.
            consume_active(&mut tabs);
            tabs.next();
            consume_active(&mut tabs);
            let tab = tabs.focused_pane_mut().unwrap();
            let sent = tab.keyboard.translate(win32, KeyboardEvent::Text('\u{14}'));
            let nothing = if win32 {
                Encoded::Win32(Vec::new())
            } else {
                Encoded::Vt(Vec::new())
            };
            assert_eq!(sent, nothing, "win32 = {win32}");
            // Without the second call, the new tab would send it.
            let mut fresh = Keyboard::default();
            assert_ne!(
                fresh.translate(win32, KeyboardEvent::Text('\u{14}')),
                nothing
            );
        }
    }

    #[test]
    fn ime_commit_goes_through_the_text_path() {
        let mut kb = Keyboard::default();
        assert_eq!(
            kb.translate(false, KeyboardEvent::Commit("é")),
            Encoded::Vt(vec![text('é')])
        );
        let Encoded::Win32(records) = kb.translate(true, KeyboardEvent::Commit("é")) else {
            panic!("win32");
        };
        let expected = |down| Win32Key {
            vk: 0,
            scan: 0,
            unicode: 0xE9,
            down,
            repeat: 1,
            control: 0,
        };
        assert_eq!(records, [expected(true), expected(false)]);
        // A commit right after a key that carried its character is still sent whole.
        let _ = kb.translate(true, KeyboardEvent::Down(&key(0x41, Some('a'), false)));
        let Encoded::Win32(records) = kb.translate(true, KeyboardEvent::Commit("é")) else {
            panic!("win32");
        };
        assert_eq!(records.len(), 2);
        let _ = kb.translate(false, KeyboardEvent::Down(&ctrl_a()));
        assert_eq!(
            kb.translate(false, KeyboardEvent::Commit("é")),
            Encoded::Vt(vec![text('é')])
        );
        // Every character of a longer commit is sent.
        let Encoded::Vt(keys) = kb.translate(false, KeyboardEvent::Commit("日本")) else {
            panic!("VT");
        };
        assert_eq!(keys, [text('日'), text('本')]);
    }

    #[test]
    fn single_pane_alt_arrows_reach_the_shell() {
        use dolf_ui::{Command, FocusDir, shortcut};
        let mut left = key(0x25, None, true);
        left.mods.alt = true;
        // One pane: Alt+Left is no shortcut and is not consumed, so it reaches the shell.
        assert_eq!(shortcut(&left, false, 1), None);
        assert!(!super::chord_consumed(&left, 1));
        // Two panes: it moves the focus, and its auto-repeat is consumed too.
        assert_eq!(
            shortcut(&left, false, 2),
            Some(Command::FocusPane(FocusDir::Left))
        );
        left.repeat = true;
        assert_eq!(shortcut(&left, false, 2), None);
        assert!(super::chord_consumed(&left, 2));
        // A split chord is consumed with any number of panes (Alt+Shift+D repeated).
        let mut split = key(0x44, None, false);
        split.mods.alt = true;
        split.mods.shift = true;
        split.repeat = true;
        assert!(super::chord_consumed(&split, 1));
        assert!(super::chord_consumed(&split, 8));
        // Ctrl+Shift+T repeated, as before.
        let mut tab = key(0x54, None, false);
        tab.mods.ctrl = true;
        tab.mods.shift = true;
        tab.repeat = true;
        assert!(super::chord_consumed(&tab, 1));
        assert!(!super::chord_consumed(&key(0x41, Some('a'), false), 2));
    }

    #[test]
    fn only_keys_that_type_return_to_the_live_screen() {
        let record = |vk, unicode, down| Win32Key {
            vk,
            scan: 0,
            unicode,
            down,
            repeat: 1,
            control: 0,
        };
        // Ctrl, Shift or Alt alone (for example before Ctrl+Shift+C) keep the selection.
        for vk in [0x10, 0x11, 0x12, 0xA0, 0xA3, 0x5B, 0x14] {
            assert!(!snaps_to_input(&[record(vk, 0, true)]), "{vk:#x}");
        }
        assert!(!snaps_to_input(&[record(0x41, 0x61, false)]), "a key-up");
        assert!(snaps_to_input(&[record(0x41, 0x61, true)]));
        assert!(snaps_to_input(&[record(0x26, 0, true)]), "an arrow");
        assert!(snaps_to_input(&[
            record(0, 0xE9, true),
            record(0, 0xE9, false)
        ]));
    }
}
