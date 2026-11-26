//! Keyboard shortcuts handled by the UI instead of being sent to the application.

use dolf_term::Scroll;
use dolf_window::KeyInput;

/// A UI command triggered by a key chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Copy,
    Paste,
    Scroll(Scroll),
    /// Opens a terminal tab (`Ctrl+Shift+T`).
    NewTab,
    /// Closes the active tab (`Ctrl+Shift+W`; plain `Ctrl+W` belongs to the shell, E3).
    CloseTab,
    /// Activates the next tab, wrapping (`Ctrl+Tab`).
    NextTab,
    /// Activates the previous tab, wrapping (`Ctrl+Shift+Tab`).
    PrevTab,
}

const VK_TAB: u16 = 0x09;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_UP: u16 = 0x26;
const VK_DOWN: u16 = 0x28;
const VK_INSERT: u16 = 0x2D;
const VK_C: u16 = 0x43;
const VK_T: u16 = 0x54;
const VK_V: u16 = 0x56;
const VK_W: u16 = 0x57;

/// Maps a key-down to a UI command (exact modifiers; never with `AltGr`).
///
/// A tab chord ([`tab_chord`]) that is an auto-repeat gives `None` (S19: holding the keys never
/// opens or closes tabs); the caller still consumes it, so it never reaches the application.
#[must_use]
pub fn shortcut(k: &KeyInput, has_selection: bool) -> Option<Command> {
    if let Some(command) = tab_chord(k) {
        return (!k.repeat).then_some(command);
    }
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

/// The tab command of a key-down, auto-repeat or not (exact modifiers; never with `Alt` or
/// `AltGr`). Such a key is always consumed by the UI.
#[must_use]
pub fn tab_chord(k: &KeyInput) -> Option<Command> {
    let m = k.mods;
    if m.alt_gr || m.alt || !m.ctrl {
        return None;
    }
    match (m.shift, k.vk) {
        (true, VK_T) => Some(Command::NewTab),
        (true, VK_W) => Some(Command::CloseTab),
        (false, VK_TAB) => Some(Command::NextTab),
        (true, VK_TAB) => Some(Command::PrevTab),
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
    fn tab_shortcuts_map_to_commands() {
        let cases = [
            (key(VK_T, true, true), Command::NewTab),
            (key(VK_W, true, true), Command::CloseTab),
            (key(VK_TAB, true, false), Command::NextTab),
            (key(VK_TAB, true, true), Command::PrevTab),
        ];
        for (k, c) in cases {
            assert_eq!(shortcut(&k, false), Some(c));
            assert_eq!(shortcut(&k, true), Some(c), "a selection changes nothing");
            assert_eq!(tab_chord(&k), Some(c));
        }
    }

    #[test]
    fn ctrl_w_alone_is_not_a_shortcut() {
        // Ctrl+W deletes the previous word in readline and PSReadLine (E3): it reaches the shell.
        assert_eq!(shortcut(&key(VK_W, true, false), false), None);
        assert_eq!(tab_chord(&key(VK_W, true, false)), None);
        assert_eq!(shortcut(&key(VK_T, true, false), false), None);
        assert_eq!(shortcut(&key(VK_TAB, false, false), false), None);
        assert_eq!(shortcut(&key(VK_TAB, false, true), false), None);
        let mut alt = key(VK_T, true, true);
        alt.mods.alt = true;
        assert_eq!(shortcut(&alt, false), None);
        assert_eq!(tab_chord(&alt), None);
    }

    #[test]
    fn repeated_tab_shortcut_is_ignored() {
        // S19: auto-repeat never opens or closes tabs; the key is still a tab chord, so the app
        // consumes it and it never reaches the application.
        for vk in [VK_T, VK_W, VK_TAB] {
            let mut k = key(vk, true, true);
            k.repeat = true;
            assert_eq!(shortcut(&k, false), None, "{vk:#x}");
            assert!(tab_chord(&k).is_some(), "{vk:#x}");
        }
        // Other shortcuts keep repeating (scrolling with a held key).
        let mut up = key(VK_UP, true, true);
        up.repeat = true;
        assert_eq!(
            shortcut(&up, false),
            Some(Command::Scroll(Scroll::Lines(1)))
        );
    }

    #[test]
    fn plain_keys_are_not_shortcuts() {
        assert_eq!(shortcut(&key(VK_C, false, false), true), None);
        assert_eq!(shortcut(&key(u16::from(b'X'), true, false), true), None);
        assert_eq!(shortcut(&key(VK_PRIOR, false, false), true), None);
    }
}
