//! Whose the characters of a key are.
//!
//! The window reports a key in two steps: the key-down, and then the characters it types. The
//! keys may change hands in between, or between two repeats of a held key: a shortcut opened a
//! pane, a click left a field, the shell of a pane ended. The characters go only to whoever got
//! the key-down, and to nobody if a shortcut used it (security rule S27: what is typed in a
//! field never reaches a session).

use dolf_ui::PaneId;
use dolf_window::KeyInput;

use crate::app::tabs::TabId;

/// What gets the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum KeyTarget {
    /// The session of a pane.
    Pane(PaneId),
    /// The search bar of a pane.
    Search(PaneId),
    /// The sidebar's search.
    Sidebar,
    /// New session's prompt, in a tab.
    Prompt(TabId),
    /// The view of a tab, with none of its fields.
    View(TabId),
}

impl KeyTarget {
    /// Whether it takes the characters of `key`. `Alt` and a letter write only in a pane, whose
    /// application may use them; `AltGr` writes everywhere, and so does the `Ctrl+Alt` that
    /// stands for it.
    fn takes_text(self, key: &KeyInput) -> bool {
        matches!(self, KeyTarget::Pane(_)) || !key.mods.alt || key.mods.ctrl
    }
}

/// The last key-down, as far as its characters go.
#[derive(Debug, Clone, Copy)]
struct LastKey {
    /// Who gets them; `None` for nobody.
    owner: Option<KeyTarget>,
    /// A key was released since.
    up: bool,
}

/// Lets each character through to the target of its key-down only.
#[derive(Debug, Default)]
pub(in crate::app) struct TextGate {
    last: Option<LastKey>,
}

impl TextGate {
    /// `key` went down (or repeats) while `target` gets the keys.
    pub(in crate::app) fn key_down(&mut self, key: &KeyInput, target: Option<KeyTarget>) {
        self.last = Some(LastKey {
            owner: target.filter(|t| t.takes_text(key)),
            up: false,
        });
    }

    /// The key that just went down was a shortcut, or the repeat of one that went down
    /// elsewhere: nobody gets its characters.
    pub(in crate::app) fn spend(&mut self) {
        if let Some(last) = &mut self.last {
            last.owner = None;
        }
    }

    /// A key was released. The characters of a real key come before any release, so what comes
    /// from now on has no key: an `Alt` code, or the text another program posts. Only a posted
    /// key has its character after its release.
    pub(in crate::app) fn key_up(&mut self) {
        if let Some(last) = &mut self.last {
            last.up = true;
        }
    }

    /// Whether `ch` goes to `target`, which gets the keys now.
    pub(in crate::app) fn admits(&mut self, ch: char, target: Option<KeyTarget>) -> bool {
        let Some(last) = self.last else {
            return true;
        };
        let own = last.owner.is_some() && last.owner == target;
        if last.up {
            self.last = None;
            // The Enter, Esc or `Ctrl` and a letter of a posted key.
            return own || !ch.is_control();
        }
        own
    }
}

#[cfg(test)]
mod tests {
    use super::super::keyboard::{Encoded, Keyboard, KeyboardEvent};
    use super::*;
    use dolf_window::KeyMods;

    const PANE: Option<KeyTarget> = Some(KeyTarget::Pane(PaneId(1)));
    const OTHER_PANE: Option<KeyTarget> = Some(KeyTarget::Pane(PaneId(2)));
    const BAR: Option<KeyTarget> = Some(KeyTarget::Search(PaneId(1)));
    const PROMPT: Option<KeyTarget> = Some(KeyTarget::Prompt(TabId(1)));
    const VIEW: Option<KeyTarget> = Some(KeyTarget::View(TabId(1)));

    fn key(vk: u8, mods: KeyMods) -> KeyInput {
        KeyInput {
            vk: u16::from(vk),
            scan: 0,
            mods,
            repeat: false,
            base_char: None,
            extended: false,
            control: 0,
            unicode: None,
        }
    }

    fn plain(vk: u8) -> KeyInput {
        key(vk, KeyMods::default())
    }

    /// What a pane sends for `ch`, in the keyboard mode `win32`, as `on_text` does it.
    fn sent(gate: &mut TextGate, win32: bool, ch: char, target: Option<KeyTarget>) -> bool {
        gate.admits(ch, target)
            && match Keyboard::default().translate(win32, KeyboardEvent::Text(ch)) {
                Encoded::Vt(keys) => !keys.is_empty(),
                Encoded::Win32(records) => !records.is_empty(),
            }
    }

    #[test]
    fn a_letter_held_since_a_field_never_reaches_a_pane() {
        for win32 in [false, true] {
            let mut gate = TextGate::default();
            gate.key_down(&plain(b'A'), BAR);
            assert!(gate.admits('a', BAR));
            // The click that takes the focus to the pane, and the repeats that follow it: the
            // pane gets the key-downs, and `on_key` spends them.
            for _ in 0..3 {
                gate.key_down(&plain(b'A'), PANE);
                gate.spend();
                assert!(!sent(&mut gate, win32, 'a', PANE), "win32 = {win32}");
            }
            gate.key_up();
            // The next press is the pane's own.
            gate.key_down(&plain(b'B'), PANE);
            assert!(sent(&mut gate, win32, 'b', PANE));
        }
    }

    #[test]
    fn the_characters_of_a_shortcut_go_nowhere() {
        // Alt+Shift+D splits: neither the pane that got it nor the new one types its `D`, nor
        // the control character of a Ctrl+Shift+T.
        for ch in ['D', '-', '+', '\u{14}'] {
            for win32 in [false, true] {
                for now in [PANE, OTHER_PANE] {
                    let mut gate = TextGate::default();
                    gate.key_down(&plain(b'D'), PANE);
                    gate.spend();
                    assert!(!sent(&mut gate, win32, ch, now), "{ch:?} {now:?}");
                }
            }
        }
    }

    #[test]
    fn a_character_stays_with_the_target_of_its_key() {
        // The pane searched ended between the key and its character; Esc closed a view; Open
        // terminal turned one into a pane; the pane that got the key ended.
        for (before, now) in [
            (BAR, OTHER_PANE),
            (VIEW, PANE),
            (PROMPT, PANE),
            (PANE, OTHER_PANE),
            (PROMPT, Some(KeyTarget::Prompt(TabId(2)))),
            (PANE, None),
        ] {
            for ch in ['a', '\r', '\u{1b}'] {
                let mut gate = TextGate::default();
                gate.key_down(&plain(b'A'), before);
                assert!(!gate.admits(ch, now), "{before:?} {now:?} {ch:?}");
                assert!(gate.admits(ch, before), "{before:?} {ch:?}");
            }
        }
    }

    #[test]
    fn alt_and_a_letter_write_only_in_a_pane() {
        let alt = KeyMods {
            alt: true,
            ..KeyMods::default()
        };
        let alt_gr = KeyMods {
            alt_gr: true,
            ..KeyMods::default()
        };
        // Left Ctrl and left Alt type what `AltGr` does (`@` on a Spanish keyboard).
        let ctrl_alt = KeyMods { ctrl: true, ..alt };
        for (mods, fields) in [(alt, false), (alt_gr, true), (ctrl_alt, true)] {
            for target in [BAR, Some(KeyTarget::Sidebar), PROMPT, VIEW, PANE] {
                let mut gate = TextGate::default();
                gate.key_down(&key(b'Q', mods), target);
                let writes = fields || target == PANE;
                assert_eq!(gate.admits('@', target), writes, "{mods:?} {target:?}");
            }
        }
    }

    #[test]
    fn text_without_a_key_goes_to_the_focus() {
        let mut gate = TextGate::default();
        assert!(gate.admits('a', PANE), "before any key");
        // An Alt code: its character comes when Alt is released.
        let alt = KeyMods {
            alt: true,
            ..KeyMods::default()
        };
        gate.key_down(&key(0x61, alt), BAR);
        gate.key_up();
        assert!(gate.admits('\u{e9}', BAR));
        // A posted Esc that closed the bar, whose character comes after its release, and the
        // text posted next.
        gate.key_down(&plain(0x1B), BAR);
        gate.key_up();
        assert!(!gate.admits('\u{1b}', PANE));
        assert!(gate.admits('t', PANE) && gate.admits('\r', PANE));
    }

    #[test]
    fn every_character_of_a_key_has_the_same_owner() {
        // A dead key and a letter that do not combine: two characters for one key-down.
        let mut gate = TextGate::default();
        gate.key_down(&plain(b'X'), PANE);
        assert!(gate.admits('\u{b4}', PANE) && gate.admits('x', PANE));
        gate.spend();
        assert!(!gate.admits('\u{b4}', PANE) && !gate.admits('x', PANE));
    }
}
