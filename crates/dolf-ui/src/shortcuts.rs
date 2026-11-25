//! Keyboard shortcuts handled by the UI instead of being sent to the application.

use dolf_term::Scroll;
use dolf_window::KeyInput;

/// A UI command triggered by a key chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Copy,
    Paste,
    Scroll(Scroll),
}

const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_UP: u16 = 0x26;
const VK_DOWN: u16 = 0x28;
const VK_INSERT: u16 = 0x2D;
const VK_C: u16 = 0x43;
const VK_V: u16 = 0x56;

/// Maps a key-down to a UI command (exact modifiers; never with `AltGr`).
#[must_use]
pub fn shortcut(k: &KeyInput, has_selection: bool) -> Option<Command> {
    let m = k.mods;
    if m.alt_gr || m.alt {
        return None;
    }
    match (m.ctrl, m.shift, k.vk) {
        (true, false, VK_C) if has_selection => Some(Command::Copy),
        (true, true, VK_C) | (true, false, VK_INSERT) => Some(Command::Copy),
        (true, _, VK_V) | (false, true, VK_INSERT) => Some(Command::Paste),
        (false, true, VK_PRIOR) => Some(Command::Scroll(Scroll::PageUp)),
        (false, true, VK_NEXT) => Some(Command::Scroll(Scroll::PageDown)),
        (true, true, VK_UP) => Some(Command::Scroll(Scroll::Lines(1))),
        (true, true, VK_DOWN) => Some(Command::Scroll(Scroll::Lines(-1))),
        (true, true, VK_HOME) => Some(Command::Scroll(Scroll::Top)),
        (true, true, VK_END) => Some(Command::Scroll(Scroll::Bottom)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolf_window::KeyMods;

    fn key(vk: u16, ctrl: bool, shift: bool) -> KeyInput {
        KeyInput {
            vk,
            scan: 0,
            mods: KeyMods {
                shift,
                ctrl,
                ..KeyMods::default()
            },
            repeat: false,
            base_char: None,
            extended: false,
            control: 0,
            unicode: None,
        }
    }

    #[test]
    fn ctrl_c_copies_only_with_selection() {
        assert_eq!(shortcut(&key(VK_C, true, false), true), Some(Command::Copy));
        assert_eq!(shortcut(&key(VK_C, true, false), false), None);
    }

    #[test]
    fn copy_and_paste_chords() {
        assert_eq!(shortcut(&key(VK_C, true, true), false), Some(Command::Copy));
        assert_eq!(
            shortcut(&key(VK_INSERT, true, false), false),
            Some(Command::Copy)
        );
        for k in [
            key(VK_V, true, false),
            key(VK_V, true, true),
            key(VK_INSERT, false, true),
        ] {
            assert_eq!(shortcut(&k, false), Some(Command::Paste));
        }
    }

    #[test]
    fn scroll_chords() {
        let cases = [
            (key(VK_PRIOR, false, true), Scroll::PageUp),
            (key(VK_NEXT, false, true), Scroll::PageDown),
            (key(VK_UP, true, true), Scroll::Lines(1)),
            (key(VK_DOWN, true, true), Scroll::Lines(-1)),
            (key(VK_HOME, true, true), Scroll::Top),
            (key(VK_END, true, true), Scroll::Bottom),
        ];
        for (k, s) in cases {
            assert_eq!(shortcut(&k, false), Some(Command::Scroll(s)));
        }
    }

    #[test]
    fn alt_gr_is_never_a_shortcut() {
        for vk in [VK_C, VK_V] {
            let mut k = key(vk, false, false);
            k.mods.alt_gr = true;
            assert_eq!(shortcut(&k, true), None);
        }
    }

    #[test]
    fn plain_keys_are_not_shortcuts() {
        assert_eq!(shortcut(&key(VK_C, false, false), true), None);
        assert_eq!(shortcut(&key(u16::from(b'X'), true, false), true), None);
        assert_eq!(shortcut(&key(VK_PRIOR, false, false), true), None);
    }
}
