//! Keys, modifiers and what a key message carries.

use super::low_word;

/// Modifier keys held when a key was pressed.
// The four flags are the public interface fixed by the plan.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyMods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Right Alt, which Windows reports as Ctrl+Alt; when set, `ctrl` and `alt` are `false`.
    pub alt_gr: bool,
}

impl KeyMods {
    /// Builds the modifiers from the raw key state. `right_alt_with_left_ctrl` is how Windows
    /// reports `AltGr` (it synthesises a left Ctrl press); it replaces `ctrl` and `alt`.
    #[allow(clippy::fn_params_excessive_bools)]
    pub(crate) fn resolve(
        shift: bool,
        ctrl: bool,
        alt: bool,
        right_alt_with_left_ctrl: bool,
    ) -> Self {
        if right_alt_with_left_ctrl {
            Self {
                shift,
                ctrl: false,
                alt: false,
                alt_gr: true,
            }
        } else {
            Self {
                shift,
                ctrl,
                alt,
                alt_gr: false,
            }
        }
    }
}

/// The pressed keys and toggles, as the console's `dwControlKeyState` reports them.
// One flag per bit of the mask.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ControlKeys {
    pub(crate) right_alt: bool,
    pub(crate) left_alt: bool,
    pub(crate) right_ctrl: bool,
    pub(crate) left_ctrl: bool,
    pub(crate) shift: bool,
    pub(crate) num_lock: bool,
    pub(crate) scroll_lock: bool,
    pub(crate) caps_lock: bool,
    pub(crate) extended: bool,
}

// The `dwControlKeyState` bits (wincon.h); `dolf_term` defines the same values.
const RIGHT_ALT_PRESSED: u32 = 0x01;
const LEFT_ALT_PRESSED: u32 = 0x02;
const RIGHT_CTRL_PRESSED: u32 = 0x04;
const LEFT_CTRL_PRESSED: u32 = 0x08;
const SHIFT_PRESSED: u32 = 0x10;
const NUMLOCK_ON: u32 = 0x20;
const SCROLLLOCK_ON: u32 = 0x40;
const CAPSLOCK_ON: u32 = 0x80;
const ENHANCED_KEY: u32 = 0x100;

impl ControlKeys {
    /// The `dwControlKeyState` mask. `AltGr` is not special: Windows reports it as Right Alt
    /// with a synthesised Left Ctrl, and so does the console.
    pub(crate) fn mask(self) -> u32 {
        [
            (self.right_alt, RIGHT_ALT_PRESSED),
            (self.left_alt, LEFT_ALT_PRESSED),
            (self.right_ctrl, RIGHT_CTRL_PRESSED),
            (self.left_ctrl, LEFT_CTRL_PRESSED),
            (self.shift, SHIFT_PRESSED),
            (self.num_lock, NUMLOCK_ON),
            (self.scroll_lock, SCROLLLOCK_ON),
            (self.caps_lock, CAPSLOCK_ON),
            (self.extended, ENHANCED_KEY),
        ]
        .into_iter()
        .filter(|&(set, _)| set)
        .fold(0, |mask, (_, bit)| mask | bit)
    }
}

/// A key press (`WM_KEYDOWN`/`WM_SYSKEYDOWN`) or release (`WM_KEYUP`/`WM_SYSKEYUP`).
/// Its `Debug` output never shows the key's character (D24, S13): `base_char` and `unicode`
/// print only whether they are set.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct KeyInput {
    /// Virtual-key code.
    pub vk: u16,
    /// Hardware scan code (bits 16-23 of lParam, without the extended-key flag).
    pub scan: u16,
    pub mods: KeyMods,
    /// The key was already down (auto-repeat); always `false` for a release.
    pub repeat: bool,
    /// The character of the key with only Shift applied (for Ctrl/Alt+letter), computed without
    /// touching the dead-key state; `None` for keys without one and for dead keys.
    pub base_char: Option<char>,
    /// An extended key (bit 24 of lParam): right Ctrl/Alt, the arrow and editing block, keypad
    /// Enter and `/`.
    pub extended: bool,
    /// The console's `dwControlKeyState`: `RIGHT_ALT_PRESSED` (0x01), `LEFT_ALT_PRESSED`
    /// (0x02), `RIGHT_CTRL_PRESSED` (0x04), `LEFT_CTRL_PRESSED` (0x08), `SHIFT_PRESSED` (0x10),
    /// `NUMLOCK_ON` (0x20), `SCROLLLOCK_ON` (0x40), `CAPSLOCK_ON` (0x80) and `ENHANCED_KEY`
    /// (0x100). `AltGr` sets Right Alt and Left Ctrl, as Windows does.
    pub control: u32,
    /// The character the key produces with every modifier and toggle as they are (control
    /// characters included, e.g. `'\r'` for Enter or U+0001 for Ctrl+A), computed without
    /// touching the dead-key state; `None` for keys without one, dead keys and keys that
    /// produce more than one character.
    pub unicode: Option<char>,
}

impl std::fmt::Debug for KeyInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyInput")
            .field("vk", &self.vk)
            .field("scan", &self.scan)
            .field("mods", &self.mods)
            .field("repeat", &self.repeat)
            .field("has_base_char", &self.base_char.is_some())
            .field("extended", &self.extended)
            .field("control", &self.control)
            .field("has_unicode", &self.unicode.is_some())
            .finish()
    }
}

/// The fields of a key message's lParam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyLparam {
    pub(crate) scan: u16,
    pub(crate) extended: bool,
    pub(crate) alt_context: bool,
    pub(crate) repeat: bool,
}

impl KeyLparam {
    pub(crate) fn parse(lparam: isize) -> Self {
        // Reinterpret the bits; only the low 32 carry key data.
        #[allow(clippy::cast_sign_loss)]
        let bits = lparam as usize;
        Self {
            scan: low_word(bits >> 16) & 0xFF,
            extended: bits & (1 << 24) != 0,
            alt_context: bits & (1 << 29) != 0,
            repeat: bits & (1 << 30) != 0,
        }
    }
}
