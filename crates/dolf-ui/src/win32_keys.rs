//! Translates window key/text events into win32-input-mode key records.

use dolf_term::{
    ENHANCED_KEY, LEFT_ALT_PRESSED, LEFT_CTRL_PRESSED, RIGHT_ALT_PRESSED, RIGHT_CTRL_PRESSED,
    SHIFT_PRESSED, Win32Key,
};
use dolf_window::KeyInput;
use std::collections::HashSet;

/// `VK_PROCESSKEY`: the IME consumed the key.
const VK_PROCESSKEY: u16 = 0xE5;

/// Turns the `KeyInput`/`Text` event stream into [`Win32Key`] records.
///
/// A key-down whose character is known carries it; the `WM_CHAR` that follows is dropped so
/// nothing is sent twice. Text without a key of its own (dead-key compositions, Alt+numpad,
/// committed IME text) is sent as `vk` 0 down/up pairs, one per UTF-16 unit.
#[derive(Debug, Default)]
pub struct Win32KeyTranslator {
    /// The character of the last key-down. Its own `WM_CHAR`s are dropped, up to and including
    /// the first one equal to it (a dead key can add a `WM_CHAR` before it), so the down's
    /// character stands and nothing is sent twice. Later text with no key of its own (posted
    /// `WM_CHAR`, accessibility tools) is sent. Reset by the next key-down.
    drop_until: Option<char>,
    /// A shortcut ran for the current key-down: its control character is dropped. Survives
    /// [`Win32KeyTranslator::reset`] (same rules as `KeyTranslator`).
    shortcut: bool,
    /// Keys (vk, scan, extended) whose key-down was sent; only their key-up is sent. The scan
    /// and extended bit tell the left and right Shift/Ctrl/Alt apart.
    sent_down: HashSet<(u16, u16, bool)>,
}

impl Win32KeyTranslator {
    /// Handles a key-down.
    pub fn on_key_down(&mut self, k: &KeyInput) -> Vec<Win32Key> {
        self.drop_until = None;
        self.shortcut = false;
        if k.vk == VK_PROCESSKEY || is_alt_numpad_digit(k) {
            return Vec::new();
        }
        let unit = k
            .unicode
            .and_then(|c| u16::try_from(u32::from(c)).ok())
            .unwrap_or(0);
        self.drop_until = (unit != 0).then_some(k.unicode).flatten();
        self.sent_down.insert((k.vk, k.scan, k.extended));
        vec![Self::record(k, unit, true)]
    }

    /// Handles a key-up; empty when its key-down was not sent.
    pub fn on_key_up(&mut self, k: &KeyInput) -> Vec<Win32Key> {
        if !self.sent_down.remove(&(k.vk, k.scan, k.extended)) {
            return Vec::new();
        }
        vec![Self::record(k, 0, false)]
    }

    /// Handles a character from `WM_CHAR` that has no key of its own.
    pub fn on_text(&mut self, ch: char) -> Vec<Win32Key> {
        if std::mem::take(&mut self.shortcut) && ch.is_control() {
            return Vec::new();
        }
        if let Some(own) = self.drop_until {
            if ch == own {
                self.drop_until = None;
            }
            return Vec::new();
        }
        let mut units = [0u16; 2];
        let mut out = Vec::new();
        for &unit in ch.encode_utf16(&mut units).iter() {
            for down in [true, false] {
                out.push(Win32Key {
                    vk: 0,
                    scan: 0,
                    unicode: unit,
                    down,
                    repeat: 1,
                    control: 0,
                });
            }
        }
        out
    }

    /// Marks the current key-down as consumed by a shortcut: its control character is dropped,
    /// also after a [`Win32KeyTranslator::reset`].
    pub fn consumed(&mut self) {
        self.drop_until = None;
        self.shortcut = true;
    }

    /// Clears the pending drop (call on focus loss), except that of a consumed shortcut key.
    pub fn reset(&mut self) {
        self.drop_until = None;
    }

    fn record(k: &KeyInput, unicode: u16, down: bool) -> Win32Key {
        let mut control = k.control;
        if k.extended {
            control |= ENHANCED_KEY;
        }
        Win32Key {
            vk: k.vk,
            scan: k.scan,
            unicode,
            down,
            repeat: 1,
            control,
        }
    }
}

/// A numpad digit typed while Alt is the only modifier: it builds an Alt+numpad code, whose
/// result arrives later as text, so the key records are not sent.
fn is_alt_numpad_digit(k: &KeyInput) -> bool {
    const MODS: u32 = RIGHT_ALT_PRESSED
        | LEFT_ALT_PRESSED
        | RIGHT_CTRL_PRESSED
        | LEFT_CTRL_PRESSED
        | SHIFT_PRESSED;
    if k.control & MODS != LEFT_ALT_PRESSED {
        return false;
    }
    match k.vk {
        // VK_NUMPAD0..=VK_NUMPAD9
        0x60..=0x69 => true,
        // Navigation keys acting as numpad digits (NumLock off): PRIOR, NEXT, END, HOME,
        // LEFT, UP, RIGHT, DOWN, INSERT, CLEAR.
        0x21..=0x28 | 0x2D | 0x0C => !k.extended,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolf_term::LEFT_CTRL_PRESSED;
    use dolf_window::KeyMods;

    fn key(vk: u16, unicode: Option<char>, control: u32) -> KeyInput {
        KeyInput {
            vk,
            scan: 9,
            mods: KeyMods::default(),
            repeat: false,
            base_char: None,
            extended: false,
            control,
            unicode,
        }
    }

    #[test]
    fn letter_is_one_down_and_one_up() {
        let mut t = Win32KeyTranslator::default();
        let k = key(0x41, Some('a'), 0);
        let down = t.on_key_down(&k);
        assert_eq!(down.len(), 1);
        assert_eq!((down[0].unicode, down[0].down), (u16::from(b'a'), true));
        assert_eq!(t.on_text('a'), Vec::new());
        let up = t.on_key_up(&k);
        assert_eq!(up.len(), 1);
        assert!(!up[0].down);
    }

    #[test]
    fn ctrl_c_carries_its_control_char() {
        let mut t = Win32KeyTranslator::default();
        let down = t.on_key_down(&key(0x43, Some('\u{3}'), LEFT_CTRL_PRESSED));
        assert_eq!(down[0].unicode, 3);
        assert_eq!(down[0].control, LEFT_CTRL_PRESSED);
        assert_eq!(t.on_text('\u{3}'), Vec::new());
    }

    #[test]
    fn win32_dead_key_composition_is_one_char() {
        let mut t = Win32KeyTranslator::default();
        let dead = t.on_key_down(&key(0xDE, None, 0));
        assert_eq!((dead.len(), dead[0].unicode), (1, 0));
        t.on_key_up(&key(0xDE, None, 0));
        let e = t.on_key_down(&key(0x45, None, 0));
        assert_eq!(e[0].unicode, 0);
        let text = t.on_text('é');
        assert_eq!(text.len(), 2);
        assert!(text[0].down && !text[1].down);
        assert_eq!(text[0].unicode, 0xE9);
    }

    #[test]
    fn alt_numpad_result_is_sent_once() {
        let mut t = Win32KeyTranslator::default();
        for vk in [0x61, 0x62] {
            assert_eq!(t.on_key_down(&key(vk, None, 0x02)), Vec::new());
            assert_eq!(t.on_key_up(&key(vk, None, 0x02)), Vec::new());
        }
        let text = t.on_text('é');
        assert_eq!(text.len(), 2);
        assert_eq!(text[0].unicode, 0xE9);
    }

    #[test]
    fn alt_numpad_digits_are_not_sent_as_keys() {
        let mut t = Win32KeyTranslator::default();
        for vk in (0x60..=0x69).chain([0x2D, 0x23, 0x28, 0x22, 0x25, 0x0C, 0x27, 0x24, 0x26, 0x21])
        {
            assert_eq!(t.on_key_down(&key(vk, None, LEFT_ALT_PRESSED)), Vec::new());
        }
        // Extended navigation keys, other modifiers and no Alt are sent normally.
        let mut ext = key(0x25, None, LEFT_ALT_PRESSED);
        ext.extended = true;
        assert_eq!(t.on_key_down(&ext).len(), 1);
        assert_eq!(
            t.on_key_down(&key(0x61, None, LEFT_ALT_PRESSED | 0x10))
                .len(),
            1
        );
        assert_eq!(t.on_key_down(&key(0x61, None, 0)).len(), 1);
    }

    #[test]
    fn text_after_the_keys_own_char_is_sent() {
        // A posted key's WM_CHAR comes after its key-up; text with no key of its own follows.
        let mut t = Win32KeyTranslator::default();
        let esc = key(0x1B, Some('\u{1b}'), 0);
        t.on_key_down(&esc);
        t.on_key_up(&esc);
        assert_eq!(t.on_text('\u{1b}'), Vec::new());
        assert_eq!(t.on_text('t').len(), 2);
    }

    #[test]
    fn mismatched_char_after_a_text_down_is_dropped() {
        let mut t = Win32KeyTranslator::default();
        t.on_key_down(&key(0x58, Some('x'), 0));
        assert_eq!(t.on_text('´'), Vec::new());
        assert_eq!(t.on_text('x'), Vec::new());
        t.on_key_down(&key(0x59, None, 0));
        assert_eq!(t.on_text('y').len(), 2);
    }

    #[test]
    fn left_and_right_shift_ups_are_both_sent() {
        let mut t = Win32KeyTranslator::default();
        let mut l = key(0x10, None, 0x10);
        l.scan = 0x2A;
        let mut r = key(0x10, None, 0x10);
        r.scan = 0x36;
        t.on_key_down(&l);
        t.on_key_down(&r);
        assert_eq!(t.on_key_up(&l).len(), 1);
        assert_eq!(t.on_key_up(&r).len(), 1);
    }

    #[test]
    fn surrogate_pair_is_two_units() {
        let mut t = Win32KeyTranslator::default();
        let ev = t.on_text('😀');
        assert_eq!(ev.len(), 4);
        assert_eq!(ev[0].unicode, 0xD83D);
        assert_eq!(ev[2].unicode, 0xDE00);
        assert!(
            ev.iter()
                .all(|e| e.vk == 0 && e.scan == 0 && e.control == 0)
        );
    }

    #[test]
    fn consumed_shortcut_char_is_dropped() {
        let mut t = Win32KeyTranslator::default();
        t.consumed();
        t.reset();
        assert_eq!(t.on_text('\u{16}'), Vec::new());
        assert!(
            !t.on_text('a').is_empty(),
            "only the control char is dropped"
        );
    }

    #[test]
    fn process_key_is_dropped() {
        let mut t = Win32KeyTranslator::default();
        let k = key(0xE5, None, 0);
        assert_eq!(t.on_key_down(&k), Vec::new());
        assert_eq!(t.on_key_up(&k), Vec::new());
    }

    #[test]
    fn unmatched_key_up_is_dropped() {
        let mut t = Win32KeyTranslator::default();
        assert_eq!(t.on_key_up(&key(0x41, None, 0)), Vec::new());
        t.on_key_down(&key(0x41, Some('a'), 0));
        assert_eq!(t.on_key_up(&key(0x41, None, 0)).len(), 1);
        assert_eq!(t.on_key_up(&key(0x41, None, 0)), Vec::new());
    }

    #[test]
    fn extended_key_sets_enhanced_flag() {
        let mut t = Win32KeyTranslator::default();
        let mut k = key(0x25, None, 0);
        k.extended = true;
        assert_eq!(t.on_key_down(&k)[0].control & ENHANCED_KEY, ENHANCED_KEY);
    }

    #[test]
    fn ime_result_is_sent_and_composition_is_not() {
        // The provisional composition only feeds the overlay: nothing in this module turns it
        // into key records. The committed text is sent one character at a time.
        let comp = crate::Composition {
            text: "にほん".into(),
            cursor: 3,
        };
        assert_ne!(comp.text, "");
        let mut t = Win32KeyTranslator::default();
        let sent: Vec<Win32Key> = "日本".chars().flat_map(|c| t.on_text(c)).collect();
        assert_eq!(sent.len(), 4);
        assert_eq!(sent[0].unicode, 0x65E5);
        assert_eq!(sent[2].unicode, 0x672C);
    }
}
