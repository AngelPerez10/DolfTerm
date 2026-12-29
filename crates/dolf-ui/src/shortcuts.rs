//! Keyboard shortcuts handled by the UI instead of being sent to the application.

use dolf_term::Scroll;
use dolf_window::KeyInput;

use crate::panes::FocusDir;

/// A UI command triggered by a key chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Copy,
    Paste,
    Scroll(Scroll),
    /// Opens the search bar of the focused pane, or goes back to it (`Ctrl+Shift+F`).
    Find,
    /// Opens a terminal tab (`Ctrl+Shift+T`).
    NewTab,
    /// Closes the active tab (`Ctrl+Shift+W`; plain `Ctrl+W` belongs to the shell, E3).
    CloseTab,
    /// Activates the next tab, wrapping (`Ctrl+Tab`).
    NextTab,
    /// Activates the previous tab, wrapping (`Ctrl+Shift+Tab`).
    PrevTab,
    /// Splits the focused pane along its longer side (`Alt+Shift+D`, E12).
    SplitAuto,
    /// Splits the focused pane, the new one below (`Alt+Shift+-`).
    SplitDown,
    /// Splits the focused pane, the new one to the right (`Alt+Shift++`, `Alt+Shift+=` on a US
    /// keyboard).
    SplitRight,
    /// Moves the focus to the neighbouring pane (`Alt+arrows`; only with more than one pane).
    FocusPane(FocusDir),
    /// Maximizes the focused pane over the others of its tab, or restores it (`Alt+Shift+Enter`,
    /// E17; only with more than one pane).
    ToggleMaximize,
}

impl Command {
    /// Whether it does something in a tab of `panes` panes. If not, its keys are the shell's.
    #[must_use]
    pub fn acts_with(self, panes: usize) -> bool {
        panes > 1 || !matches!(self, Command::FocusPane(_) | Command::ToggleMaximize)
    }
}

const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_INSERT: u16 = 0x2D;
const VK_C: u16 = 0x43;
const VK_D: u16 = 0x44;
const VK_F: u16 = 0x46;
const VK_T: u16 = 0x54;
const VK_V: u16 = 0x56;
const VK_W: u16 = 0x57;
const VK_OEM_PLUS: u16 = 0xBB;
const VK_OEM_MINUS: u16 = 0xBD;

/// Maps a key-down to a UI command (exact modifiers; never with `AltGr`).
///
/// A tab chord ([`tab_chord`]) or pane chord ([`pane_chord`]) that is an auto-repeat gives
/// `None` (S19: holding the keys never opens or closes tabs or panes); the caller still consumes
/// it, so it never reaches the application. The chords that need another pane are not a shortcut in
/// a tab of one and reach the shell ([`Command::acts_with`]).
#[must_use]
pub fn shortcut(k: &KeyInput, has_selection: bool, pane_count: usize) -> Option<Command> {
    if let Some(command) = tab_chord(k) {
        return (!k.repeat).then_some(command);
    }
    if let Some(command) = pane_chord(k) {
        return (command.acts_with(pane_count) && !k.repeat).then_some(command);
    }
    let m = k.mods;
    if m.alt_gr || m.alt {
        return None;
    }
    match (m.ctrl, m.shift, k.vk) {
        (true, false, VK_C) if has_selection => Some(Command::Copy),
        (true, true, VK_C) | (true, false, VK_INSERT) => Some(Command::Copy),
        (true, _, VK_V) | (false, true, VK_INSERT) => Some(Command::Paste),
        (true, true, VK_F) => Some(Command::Find),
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

/// The pane command of a key-down, auto-repeat or not: `Alt` alone as modifier (never `Ctrl` or
/// `AltGr`), with `Shift` for the splits and the maximize and without it for the focus moves. This
/// returns it whatever the pane count, so the caller must consume it only if
/// [`Command::acts_with`] says so.
#[must_use]
pub fn pane_chord(k: &KeyInput) -> Option<Command> {
    let m = k.mods;
    if !m.alt || m.ctrl || m.alt_gr {
        return None;
    }
    match (m.shift, k.vk) {
        (true, VK_D) => Some(Command::SplitAuto),
        (true, VK_OEM_MINUS) => Some(Command::SplitDown),
        (true, VK_OEM_PLUS) => Some(Command::SplitRight),
        (true, VK_RETURN) => Some(Command::ToggleMaximize),
        (false, VK_LEFT) => Some(Command::FocusPane(FocusDir::Left)),
        (false, VK_RIGHT) => Some(Command::FocusPane(FocusDir::Right)),
        (false, VK_UP) => Some(Command::FocusPane(FocusDir::Up)),
        (false, VK_DOWN) => Some(Command::FocusPane(FocusDir::Down)),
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
        assert_eq!(
            shortcut(&key(VK_C, true, false), true, 1),
            Some(Command::Copy)
        );
        assert_eq!(shortcut(&key(VK_C, true, false), false, 1), None);
    }

    #[test]
    fn copy_and_paste_chords() {
        assert_eq!(
            shortcut(&key(VK_C, true, true), false, 1),
            Some(Command::Copy)
        );
        assert_eq!(
            shortcut(&key(VK_INSERT, true, false), false, 1),
            Some(Command::Copy)
        );
        for k in [
            key(VK_V, true, false),
            key(VK_V, true, true),
            key(VK_INSERT, false, true),
        ] {
            assert_eq!(shortcut(&k, false, 1), Some(Command::Paste));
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
            assert_eq!(shortcut(&k, false, 1), Some(Command::Scroll(s)));
        }
    }

    #[test]
    fn ctrl_shift_f_finds() {
        assert_eq!(
            shortcut(&key(VK_F, true, true), false, 1),
            Some(Command::Find)
        );
        // Plain Ctrl+F belongs to the shell.
        assert_eq!(shortcut(&key(VK_F, true, false), true, 1), None);
        let mut alt = key(VK_F, true, true);
        alt.mods.alt = true;
        assert_eq!(shortcut(&alt, false, 1), None);
    }

    #[test]
    fn alt_gr_is_never_a_shortcut() {
        for vk in [VK_C, VK_V] {
            let mut k = key(vk, false, false);
            k.mods.alt_gr = true;
            assert_eq!(shortcut(&k, true, 1), None);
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
            assert_eq!(shortcut(&k, false, 1), Some(c));
            assert_eq!(
                shortcut(&k, true, 1),
                Some(c),
                "a selection changes nothing"
            );
            assert_eq!(tab_chord(&k), Some(c));
        }
    }

    #[test]
    fn ctrl_w_alone_is_not_a_shortcut() {
        // Ctrl+W deletes the previous word in readline and PSReadLine (E3): it reaches the shell.
        assert_eq!(shortcut(&key(VK_W, true, false), false, 1), None);
        assert_eq!(tab_chord(&key(VK_W, true, false)), None);
        assert_eq!(shortcut(&key(VK_T, true, false), false, 1), None);
        assert_eq!(shortcut(&key(VK_TAB, false, false), false, 1), None);
        assert_eq!(shortcut(&key(VK_TAB, false, true), false, 1), None);
        let mut alt = key(VK_T, true, true);
        alt.mods.alt = true;
        assert_eq!(shortcut(&alt, false, 1), None);
        assert_eq!(tab_chord(&alt), None);
    }

    #[test]
    fn repeated_tab_shortcut_is_ignored() {
        // S19: auto-repeat never opens or closes tabs; the key is still a tab chord, so the app
        // consumes it and it never reaches the application.
        for vk in [VK_T, VK_W, VK_TAB] {
            let mut k = key(vk, true, true);
            k.repeat = true;
            assert_eq!(shortcut(&k, false, 1), None, "{vk:#x}");
            assert!(tab_chord(&k).is_some(), "{vk:#x}");
        }
        // Other shortcuts keep repeating (scrolling with a held key).
        let mut up = key(VK_UP, true, true);
        up.repeat = true;
        assert_eq!(
            shortcut(&up, false, 1),
            Some(Command::Scroll(Scroll::Lines(1)))
        );
    }

    fn alt_key(vk: u16, shift: bool) -> KeyInput {
        let mut k = key(vk, false, shift);
        k.mods.alt = true;
        k
    }

    #[test]
    fn pane_chords_map_and_respect_altgr_and_repeat() {
        let cases = [
            (alt_key(VK_D, true), Command::SplitAuto),
            (alt_key(VK_OEM_MINUS, true), Command::SplitDown),
            (alt_key(VK_OEM_PLUS, true), Command::SplitRight),
        ];
        for (k, c) in cases {
            assert_eq!(pane_chord(&k), Some(c));
            assert_eq!(shortcut(&k, false, 1), Some(c));
            assert_eq!(shortcut(&k, true, 3), Some(c));
        }
        let focus = [
            (VK_LEFT, FocusDir::Left),
            (VK_RIGHT, FocusDir::Right),
            (VK_UP, FocusDir::Up),
            (VK_DOWN, FocusDir::Down),
        ];
        for (vk, dir) in focus {
            let k = alt_key(vk, false);
            assert_eq!(pane_chord(&k), Some(Command::FocusPane(dir)));
            assert_eq!(shortcut(&k, false, 2), Some(Command::FocusPane(dir)));
            assert_eq!(
                shortcut(&k, false, 1),
                None,
                "one pane: the key reaches the shell"
            );
            // Shift changes an arrow into a plain key for the shell.
            assert_eq!(pane_chord(&alt_key(vk, true)), None);
        }
        // Alt+Shift+Enter, as the arrows, needs another pane; Alt+Enter is the shell's.
        let enter = alt_key(VK_RETURN, true);
        assert_eq!(shortcut(&enter, true, 2), Some(Command::ToggleMaximize));
        assert_eq!(shortcut(&enter, false, 1), None);
        assert_eq!(pane_chord(&alt_key(VK_RETURN, false)), None);
        let mut gr = key(VK_D, false, true);
        gr.mods.alt_gr = true;
        assert_eq!(pane_chord(&gr), None);
        assert_eq!(shortcut(&gr, false, 2), None);
        // Ctrl+Alt is not a pane chord; neither is Alt+D without Shift.
        let mut ctrl_alt = alt_key(VK_D, true);
        ctrl_alt.mods.ctrl = true;
        assert_eq!(pane_chord(&ctrl_alt), None);
        assert_eq!(pane_chord(&alt_key(VK_D, false)), None);
        assert_eq!(pane_chord(&key(VK_D, false, true)), None);
        // An auto-repeat does nothing but is still a pane chord (consumed).
        let mut held = alt_key(VK_D, true);
        held.repeat = true;
        assert_eq!(shortcut(&held, false, 2), None);
        assert_eq!(pane_chord(&held), Some(Command::SplitAuto));
    }

    #[test]
    fn altgr_and_repeat_never_split() {
        for vk in [
            VK_LEFT,
            VK_RIGHT,
            VK_UP,
            VK_DOWN,
            VK_D,
            VK_OEM_MINUS,
            VK_OEM_PLUS,
            VK_RETURN,
        ] {
            for shift in [false, true] {
                let mut gr = key(vk, false, shift);
                gr.mods.alt_gr = true;
                assert_eq!(pane_chord(&gr), None, "{vk:#x}");
                assert_eq!(shortcut(&gr, false, 8), None, "{vk:#x}");
            }
        }
        for vk in [VK_D, VK_OEM_MINUS, VK_OEM_PLUS] {
            let mut k = alt_key(vk, true);
            k.repeat = true;
            assert_eq!(shortcut(&k, false, 8), None, "{vk:#x}");
        }
        let mut k = alt_key(VK_LEFT, false);
        k.repeat = true;
        assert_eq!(shortcut(&k, false, 8), None);
    }

    #[test]
    fn plain_keys_are_not_shortcuts() {
        assert_eq!(shortcut(&key(VK_C, false, false), true, 1), None);
        assert_eq!(shortcut(&key(u16::from(b'X'), true, false), true, 1), None);
        assert_eq!(shortcut(&key(VK_PRIOR, false, false), true, 1), None);
    }
}
