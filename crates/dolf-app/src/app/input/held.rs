//! The keys that are down, and where each one went down.
//!
//! The keys may change hands while one is held: Enter opened a terminal, Esc closed a view, a
//! shell ended and the focus went to the next pane. Whoever has them then never saw that key go
//! down, so it gets neither its repeats (an Enter held after `exit` would run what is half
//! written in the next pane) nor its release: a key-up without its key-down never reaches a shell.

use dolf_ui::PaneId;
use dolf_window::KeyInput;

/// Where a key went down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// In a view or a text field, or used up before the shell of its pane got it.
    Elsewhere,
    Pane(PaneId),
}

/// The keys that went down and are not released yet, modifiers too (`Ctrl` of a `Ctrl+Tab` that
/// left a view). Each virtual key is kept once, so the set is bounded by the keyboard.
#[derive(Debug, Default)]
pub(in crate::app) struct HeldKeys(Vec<(u16, Origin)>);

impl HeldKeys {
    fn set(&mut self, vk: u16, origin: Origin) {
        self.0.retain(|&(held, _)| held != vk);
        self.0.push((vk, origin));
    }

    /// A key-down that is not of a shell: of a view or a field, or used up by its pane.
    pub(in crate::app) fn elsewhere_down(&mut self, vk: u16) {
        self.set(vk, Origin::Elsewhere);
    }

    /// Whether the key went down in a view or a field and is not released yet.
    pub(in crate::app) fn is_elsewhere(&self, vk: u16) -> bool {
        self.0.contains(&(vk, Origin::Elsewhere))
    }

    /// A key-down arriving at `pane`: `true` if it is the repeat of a key that went down in
    /// another place, which is dropped. A new press is the pane's own, and so is its release; and
    /// so is a key that nobody saw go down (it was, when the window got the focus), of the first
    /// pane it repeats in.
    pub(in crate::app) fn pane_down(&mut self, key: &KeyInput, pane: PaneId) -> bool {
        let held = self.0.iter().find(|held| held.0 == key.vk);
        if key.repeat
            && let Some(&(_, origin)) = held
        {
            return origin != Origin::Pane(pane);
        }
        self.set(key.vk, Origin::Pane(pane));
        false
    }

    /// A key-up while `pane` has the keys (`None`: a view): `true` if its key went down in another
    /// place, and it is dropped.
    pub(in crate::app) fn up(&mut self, vk: u16, pane: Option<PaneId>) -> bool {
        let Some(at) = self.0.iter().position(|&(held, _)| held == vk) else {
            return false;
        };
        let (_, origin) = self.0.swap_remove(at);
        pane.is_none_or(|pane| origin != Origin::Pane(pane))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolf_window::KeyMods;

    const VK_RETURN: u16 = 0x0D;
    const VK_CONTROL: u16 = 0x11;
    const VK_TAB: u16 = 0x09;
    const PANE: PaneId = PaneId(1);
    const NEXT: PaneId = PaneId(2);

    fn key(vk: u16, repeat: bool) -> KeyInput {
        KeyInput {
            vk,
            scan: 0,
            mods: KeyMods::default(),
            repeat,
            base_char: None,
            extended: false,
            control: 0,
            unicode: None,
        }
    }

    #[test]
    fn enter_that_opened_a_terminal_is_dropped_there_until_released() {
        let mut held = HeldKeys::default();
        held.elsewhere_down(VK_RETURN);
        assert!(held.pane_down(&key(VK_RETURN, true), PANE));
        assert!(!held.pane_down(&key(0x41, true), PANE), "another key");
        assert!(held.up(VK_RETURN, Some(PANE)), "its release is dropped too");
        assert!(!held.pane_down(&key(VK_RETURN, true), PANE));
        // A new press in the terminal is the terminal's own, release included.
        held.elsewhere_down(VK_RETURN);
        assert!(!held.pane_down(&key(VK_RETURN, false), PANE));
        assert!(!held.up(VK_RETURN, Some(PANE)));
    }

    #[test]
    fn modifier_released_after_leaving_a_view_never_reaches_the_shell() {
        // Ctrl+Tab in a view: Ctrl and Tab go down there, then a terminal is active.
        let mut held = HeldKeys::default();
        held.elsewhere_down(VK_CONTROL);
        held.elsewhere_down(VK_TAB);
        // Ctrl still held auto-repeats into the terminal: dropped.
        assert!(held.pane_down(&key(VK_CONTROL, true), PANE));
        // Both releases are dropped, whatever their order.
        assert!(held.up(VK_TAB, Some(PANE)));
        assert!(held.up(VK_CONTROL, Some(PANE)), "it would be unmatched");
        // Released once only: the next Ctrl press and release belong to the terminal.
        assert!(!held.pane_down(&key(VK_CONTROL, false), PANE));
        assert!(!held.up(VK_CONTROL, Some(PANE)));
    }

    #[test]
    fn a_key_held_in_a_pane_is_not_of_the_next_one() {
        let mut held = HeldKeys::default();
        assert!(!held.pane_down(&key(VK_RETURN, false), PANE));
        assert!(!held.pane_down(&key(VK_RETURN, true), PANE), "its own");
        // Its shell ends.
        assert!(held.pane_down(&key(VK_RETURN, true), NEXT));
        assert!(held.pane_down(&key(VK_RETURN, true), NEXT), "every repeat");
        assert!(held.up(VK_RETURN, Some(NEXT)));
        assert!(!held.pane_down(&key(VK_RETURN, false), NEXT));
        assert!(!held.up(VK_RETURN, Some(NEXT)));
        // Back in its pane before it is released, it is that pane's again.
        assert!(!held.pane_down(&key(VK_RETURN, false), PANE));
        assert!(held.pane_down(&key(VK_RETURN, true), NEXT));
        assert!(!held.pane_down(&key(VK_RETURN, true), PANE));
        assert!(!held.up(VK_RETURN, Some(PANE)));
    }

    #[test]
    fn a_key_held_since_before_the_window_had_the_focus_is_of_one_pane() {
        let mut held = HeldKeys::default();
        assert!(!held.pane_down(&key(VK_RETURN, true), PANE));
        assert!(held.pane_down(&key(VK_RETURN, true), NEXT));
        assert!(!held.pane_down(&key(VK_RETURN, true), PANE));
        assert!(held.up(VK_RETURN, Some(NEXT)));
    }

    #[test]
    fn a_key_held_in_a_pane_is_not_of_a_view() {
        let mut held = HeldKeys::default();
        assert!(!held.pane_down(&key(VK_RETURN, false), PANE));
        assert!(!held.is_elsewhere(VK_RETURN), "a field ignores its repeats");
        assert!(held.up(VK_RETURN, None));
        held.elsewhere_down(VK_RETURN);
        assert!(held.is_elsewhere(VK_RETURN));
    }
}
