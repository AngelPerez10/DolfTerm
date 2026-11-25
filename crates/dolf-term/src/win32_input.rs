//! `ConPTY`'s `win32-input-mode` (DECSET 9001): detection and key encoding.
//!
//! [`ModeScanner`] watches the raw PTY output, never alters it, and follows `CSI ? … h|l` for
//! mode 9001 (the engine itself ignores that mode). [`encode_win32_key`] builds the
//! `ESC [ Vk ; Sc ; Uc ; Kd ; Cs ; Rc _` sequence that `ConPTY` expects while the mode is on.

const ESC: u8 = 0x1b;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

/// Longest CSI (after `ESC [`) the scanner follows; anything longer is abandoned.
const MAX_CSI_BYTES: usize = 64;

const WIN32_INPUT_MODE: u32 = 9001;

pub const RIGHT_ALT_PRESSED: u32 = 0x01;
pub const LEFT_ALT_PRESSED: u32 = 0x02;
pub const RIGHT_CTRL_PRESSED: u32 = 0x04;
pub const LEFT_CTRL_PRESSED: u32 = 0x08;
pub const SHIFT_PRESSED: u32 = 0x10;
pub const NUMLOCK_ON: u32 = 0x20;
pub const SCROLLLOCK_ON: u32 = 0x40;
pub const CAPSLOCK_ON: u32 = 0x80;
pub const ENHANCED_KEY: u32 = 0x100;

/// One key event in Win32 `KEY_EVENT_RECORD` terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Win32Key {
    /// Virtual-key code.
    pub vk: u16,
    /// Hardware scan code.
    pub scan: u16,
    /// One UTF-16 code unit, or 0 when the key produces no character.
    pub unicode: u16,
    /// `true` for key down, `false` for key up.
    pub down: bool,
    pub repeat: u16,
    /// `dwControlKeyState` mask (see the `*_PRESSED` / `*_ON` / `ENHANCED_KEY` constants).
    pub control: u32,
}

/// Encode a key event; all six fields are always written, in decimal.
#[must_use]
pub fn encode_win32_key(k: &Win32Key) -> Vec<u8> {
    format!(
        "\x1b[{};{};{};{};{};{}_",
        k.vk,
        k.scan,
        k.unicode,
        u8::from(k.down),
        k.control,
        k.repeat
    )
    .into_bytes()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    /// After `ESC`.
    Esc,
    /// After `ESC [`: only `?` starts a private CSI.
    Csi,
    /// Inside `CSI ? …`.
    Private,
}

/// Passive scanner for `CSI ? … h|l` carrying mode 9001. Only `ESC [` introduces a CSI: the
/// engine does not treat the 8-bit C1 `0x9B` as one (bytes `>= 0x80` are UTF-8 text there).
pub(crate) struct ModeScanner {
    state: State,
    enabled: bool,
    /// Bytes consumed since `ESC [ ?`.
    len: usize,
    /// Current parameter value (saturating).
    param: u32,
    found: bool,
    /// A byte other than digits and `;` was seen: not a plain mode list.
    invalid: bool,
}

impl ModeScanner {
    pub(crate) fn new() -> ModeScanner {
        ModeScanner {
            state: State::Ground,
            enabled: false,
            len: 0,
            param: 0,
            found: false,
            invalid: false,
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn scan(&mut self, input: &[u8]) {
        for &b in input {
            self.step(b);
        }
    }

    fn step(&mut self, b: u8) {
        match self.state {
            State::Ground => {
                if b == ESC {
                    self.state = State::Esc;
                }
            }
            State::Esc => match b {
                b'[' => self.state = State::Csi,
                b'c' => {
                    self.enabled = false;
                    self.state = State::Ground;
                }
                ESC => {}
                _ => self.state = State::Ground,
            },
            State::Csi => match b {
                b'?' => {
                    self.state = State::Private;
                    self.len = 0;
                    self.param = 0;
                    self.found = false;
                    self.invalid = false;
                }
                ESC => self.state = State::Esc,
                _ => self.state = State::Ground,
            },
            State::Private => self.step_private(b),
        }
    }

    fn step_private(&mut self, b: u8) {
        match b {
            ESC => {
                self.state = State::Esc;
                return;
            }
            CAN | SUB => {
                self.state = State::Ground;
                return;
            }
            _ => {}
        }
        self.len += 1;
        if self.len > MAX_CSI_BYTES {
            self.state = State::Ground;
            return;
        }
        match b {
            b'0'..=b'9' => {
                self.param = self
                    .param
                    .saturating_mul(10)
                    .saturating_add(u32::from(b - b'0'));
            }
            b';' => self.end_param(),
            // Final byte.
            0x40..=0x7e => {
                self.end_param();
                if !self.invalid && self.found && (b == b'h' || b == b'l') {
                    self.enabled = b == b'h';
                }
                self.state = State::Ground;
            }
            // Other C0 controls do not end the CSI in the parser.
            0x00..=0x1f => {}
            _ => self.invalid = true,
        }
    }

    fn end_param(&mut self) {
        if self.param == WIN32_INPUT_MODE {
            self.found = true;
        }
        self.param = 0;
    }
}
