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
    swallow_next_text: bool,
}

impl KeyTranslator {
    /// Handles a key-down. `Some` means the key was translated here and the next text event
    /// is dropped; `None` means the text event carries the input.
    pub fn on_key(&mut self, k: &KeyInput) -> Option<KeyEvent> {
        // A new key-down supersedes any pending swallow (keys like arrows produce no char).
        self.swallow_next_text = false;
        let key = if let Some(special) = special_key(k.vk) {
            special
        } else if (k.mods.ctrl || k.mods.alt) && !k.mods.alt_gr {
            Key::Char(k.base_char?)
        } else {
            return None;
        };
        self.swallow_next_text = true;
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

    /// Handles a character from `WM_CHAR`; `None` when it belongs to a key already handled.
    pub fn on_text(&mut self, ch: char) -> Option<KeyEvent> {
        if std::mem::take(&mut self.swallow_next_text) {
            return None;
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
        }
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
        assert_eq!(t.on_text('x'), None);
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
}
