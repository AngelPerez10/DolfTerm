//! Translates window key/text events into terminal [`KeyEvent`]s.

use dolf_term::{Key, KeyEvent, Modifiers};
use dolf_window::KeyInput;

/// Turns the `KeyInput`/`Text` event stream into terminal key events.
///
/// Special keys and Ctrl/Alt combinations are produced from the key-down; the `WM_CHAR` that
/// follows such a key-down is swallowed so nothing is sent twice. Plain text, Shift, `AltGr`
/// and dead-key compositions come from the text events.
#[derive(Debug, Default)]
pub struct KeyTranslator {
    pending: Swallow,
    /// The current key-down ran a shortcut ([`KeyTranslator::consumed`]): its control
    /// character must never reach the application. Kept apart from `pending` because a
    /// shortcut can open a modal dialog, whose focus loss ([`KeyTranslator::reset`]) is
    /// delivered before the `WM_CHAR` that `TranslateMessage` already queued for the key; only
    /// the next key-down or text event ends it.
    shortcut: bool,
}

/// Which character the next text event may be dropped for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Swallow {
    #[default]
    Nothing,
    /// After a special key: only its own control character (a pending dead-key accent is kept).
    ControlOnly,
    /// After a Ctrl/Alt chord: exactly one character, whatever it is.
    Any,
}

impl KeyTranslator {
    /// Handles a key-down. `Some` means the key was translated here and the next text event
    /// is dropped; `None` means the text event carries the input.
    pub fn on_key(&mut self, k: &KeyInput) -> Option<KeyEvent> {
        // A new key-down supersedes any pending swallow (keys like arrows produce no char).
        self.pending = Swallow::Nothing;
        self.shortcut = false;
        let (key, pending) = if let Some(special) = special_key(k.vk) {
            (special, Swallow::ControlOnly)
        } else if (k.mods.ctrl || k.mods.alt) && !k.mods.alt_gr {
            (Key::Char(k.base_char?), Swallow::Any)
        } else {
            return None;
        };
        self.pending = pending;
        Some(KeyEvent {
            key,
            mods: Modifiers {
                shift: k.mods.shift,
                ctrl: k.mods.ctrl,
                alt: k.mods.alt,
            },
            vk: k.vk,
            scan: k.scan,
        })
    }

    /// Clears any pending swallow (call on focus loss), except that of a key consumed by a
    /// shortcut, which only the next key-down or text event ends.
    pub fn reset(&mut self) {
        self.pending = Swallow::Nothing;
    }

    /// Marks the current key-down as consumed by a shortcut: the next text event is dropped
    /// only if it is a control character, so a key that produces no character swallows nothing.
    /// It survives [`KeyTranslator::reset`] (see the `shortcut` field).
    pub fn consumed(&mut self) {
        self.pending = Swallow::Nothing;
        self.shortcut = true;
    }

    /// Handles a character from `WM_CHAR`; `None` when it belongs to a key already handled.
    pub fn on_text(&mut self, ch: char) -> Option<KeyEvent> {
        if std::mem::take(&mut self.shortcut) && ch.is_control() {
            return None;
        }
        match self.pending {
            Swallow::Any => {
                self.pending = Swallow::Nothing;
                return None;
            }
            Swallow::ControlOnly if ch.is_control() => {
                self.pending = Swallow::Nothing;
                return None;
            }
            Swallow::ControlOnly | Swallow::Nothing => {}
        }
        Some(KeyEvent {
            key: Key::Char(ch),
            mods: Modifiers::default(),
            vk: 0,
            scan: 0,
        })
    }
}

fn special_key(vk: u16) -> Option<Key> {
    Some(match vk {
        0x08 => Key::Backspace,
        0x09 => Key::Tab,
        0x0D => Key::Enter,
        0x1B => Key::Escape,
        0x21 => Key::PageUp,
        0x22 => Key::PageDown,
        0x23 => Key::End,
        0x24 => Key::Home,
        0x25 => Key::Left,
        0x26 => Key::Up,
        0x27 => Key::Right,
        0x28 => Key::Down,
        0x2D => Key::Insert,
        0x2E => Key::Delete,
        // VK_F1..=VK_F24
        0x70..=0x87 => Key::F(u8::try_from(vk - 0x70 + 1).ok()?),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolf_window::KeyMods;

    fn input(vk: u16, mods: KeyMods, base: Option<char>) -> KeyInput {
        KeyInput {
            vk,
            scan: 7,
            mods,
            repeat: false,
            base_char: base,
            extended: false,
            control: 0,
            unicode: None,
        }
    }

    #[test]
    fn consumed_key_swallows_only_its_control_char() {
        let mut t = KeyTranslator::default();
        t.consumed();
        assert_eq!(t.on_text('\u{16}'), None);
        t.consumed();
        assert!(t.on_text('a').is_some());
    }

    #[test]
    fn consumed_swallow_survives_focus_reset() {
        // Ctrl+V opens a dialog: the focus loss arrives before the queued WM_CHAR 0x16.
        let mut t = KeyTranslator::default();
        t.consumed();
        t.reset();
        assert_eq!(t.on_text('\u{16}'), None);
        assert!(
            t.on_text('a').is_some(),
            "only the shortcut's own char is dropped"
        );
        // The next key-down ends the swallow even if the shortcut produced no character.
        t.consumed();
        t.reset();
        assert_eq!(
            t.on_key(&input(u16::from(b'A'), KeyMods::default(), Some('a'))),
            None
        );
        assert!(t.on_text('\u{16}').is_some());
    }

    #[test]
    fn plain_text_comes_from_wm_char() {
        let mut t = KeyTranslator::default();
        assert_eq!(
            t.on_key(&input(u16::from(b'A'), KeyMods::default(), Some('a'))),
            None
        );
        let ev = t.on_text('a').expect("text");
        assert_eq!(ev.key, Key::Char('a'));
        assert_eq!(ev.mods, Modifiers::default());
    }

    #[test]
    fn ctrl_c_comes_from_keydown_and_swallows_char() {
        let mut t = KeyTranslator::default();
        let mods = KeyMods {
            ctrl: true,
            ..KeyMods::default()
        };
        let ev = t
            .on_key(&input(u16::from(b'C'), mods, Some('c')))
            .expect("key");
        assert_eq!(ev.key, Key::Char('c'));
        assert!(ev.mods.ctrl && !ev.mods.alt);
        assert_eq!((ev.vk, ev.scan), (u16::from(b'C'), 7));
        assert_eq!(t.on_text('\u{3}'), None);
        assert!(t.on_text('x').is_some(), "only one char is swallowed");
    }

    #[test]
    fn alt_gr_text_is_not_ctrl_alt() {
        let mut t = KeyTranslator::default();
        let mods = KeyMods {
            alt_gr: true,
            ..KeyMods::default()
        };
        assert_eq!(t.on_key(&input(u16::from(b'Q'), mods, Some('q'))), None);
        let ev = t.on_text('@').expect("text");
        assert_eq!(ev.key, Key::Char('@'));
        assert!(!ev.mods.ctrl && !ev.mods.alt);
    }

    #[test]
    fn arrows_and_function_keys_map() {
        let mut t = KeyTranslator::default();
        let up = t
            .on_key(&input(0x26, KeyMods::default(), None))
            .expect("up");
        assert_eq!(up.key, Key::Up);
        assert_eq!(t.on_text('\u{1b}'), None);
        assert!(
            t.on_text('x').is_some(),
            "printable text is never swallowed after a special key"
        );
        let f5 = t
            .on_key(&input(0x74, KeyMods::default(), None))
            .expect("f5");
        assert_eq!(f5.key, Key::F(5));
        let f24 = t
            .on_key(&input(0x87, KeyMods::default(), None))
            .expect("f24");
        assert_eq!(f24.key, Key::F(24));
        assert_eq!(t.on_key(&input(0x88, KeyMods::default(), None)), None);
        assert_eq!(t.on_key(&input(0x6F, KeyMods::default(), None)), None);
        for (vk, key) in [
            (0x24, Key::Home),
            (0x23, Key::End),
            (0x21, Key::PageUp),
            (0x22, Key::PageDown),
            (0x2D, Key::Insert),
            (0x2E, Key::Delete),
            (0x25, Key::Left),
            (0x27, Key::Right),
            (0x28, Key::Down),
        ] {
            let ev = t.on_key(&input(vk, KeyMods::default(), None)).expect("key");
            assert_eq!(ev.key, key);
        }
    }

    #[test]
    fn enter_tab_backspace_escape_map() {
        let mut t = KeyTranslator::default();
        for (vk, key, ch) in [
            (0x0D, Key::Enter, '\r'),
            (0x09, Key::Tab, '\t'),
            (0x08, Key::Backspace, '\u{8}'),
            (0x1B, Key::Escape, '\u{1b}'),
        ] {
            let ev = t.on_key(&input(vk, KeyMods::default(), None)).expect("key");
            assert_eq!(ev.key, key);
            assert_eq!(t.on_text(ch), None);
        }
    }

    #[test]
    fn dead_key_composition_passes_through() {
        let mut t = KeyTranslator::default();
        assert_eq!(t.on_key(&input(0xDE, KeyMods::default(), None)), None);
        let ev = t.on_text('é').expect("composed char");
        assert_eq!(ev.key, Key::Char('é'));
    }

    #[test]
    fn alt_letter_and_repeat_translate() {
        let mut t = KeyTranslator::default();
        let mods = KeyMods {
            alt: true,
            ..KeyMods::default()
        };
        let mut k = input(u16::from(b'B'), mods, Some('b'));
        k.repeat = true;
        let ev = t.on_key(&k).expect("key");
        assert!(ev.mods.alt && !ev.mods.ctrl);
        assert_eq!(t.on_text('b'), None);
    }

    #[test]
    fn dead_key_then_special_key_keeps_accent_and_drops_control_char() {
        for (vk, ctrl_char) in [
            (0x0D, '\r'),
            (0x08, '\u{8}'),
            (0x09, '\t'),
            (0x1B, '\u{1b}'),
        ] {
            let mut t = KeyTranslator::default();
            assert_eq!(t.on_key(&input(0xDE, KeyMods::default(), None)), None);
            assert!(t.on_key(&input(vk, KeyMods::default(), None)).is_some());
            let accent = t.on_text('´').expect("accent is kept");
            assert_eq!(accent.key, Key::Char('´'));
            assert_eq!(t.on_text(ctrl_char), None, "own control char swallowed");
            assert!(t.on_text('a').is_some());
        }
    }

    #[test]
    fn reset_clears_pending_swallow() {
        let mut t = KeyTranslator::default();
        let ctrl = KeyMods {
            ctrl: true,
            ..KeyMods::default()
        };
        assert!(t.on_key(&input(u16::from(b'C'), ctrl, Some('c'))).is_some());
        t.reset();
        assert!(t.on_text('é').is_some());
    }

    #[test]
    fn ctrl_shift_letter_keeps_both_modifiers() {
        let mut t = KeyTranslator::default();
        let mods = KeyMods {
            ctrl: true,
            shift: true,
            ..KeyMods::default()
        };
        let ev = t
            .on_key(&input(u16::from(b'C'), mods, Some('C')))
            .expect("key");
        assert_eq!(ev.key, Key::Char('C'));
        assert!(ev.mods.ctrl && ev.mods.shift && !ev.mods.alt);
    }

    #[test]
    fn shift_tab_maps_to_tab_with_shift() {
        let mut t = KeyTranslator::default();
        let mods = KeyMods {
            shift: true,
            ..KeyMods::default()
        };
        let ev = t.on_key(&input(0x09, mods, None)).expect("key");
        assert_eq!(ev.key, Key::Tab);
        assert!(ev.mods.shift);
    }

    #[test]
    fn numpad_digit_comes_from_text() {
        let mut t = KeyTranslator::default();
        assert_eq!(t.on_key(&input(0x67, KeyMods::default(), None)), None);
        let ev = t.on_text('7').expect("text");
        assert_eq!(ev.key, Key::Char('7'));
    }
}
