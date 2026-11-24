//! Keyboard encoding: maps a logical key event to the bytes an xterm-compatible application expects.

const ESC: u8 = 0x1b;

/// A logical key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    F(u8),
}

/// Modifier state accompanying a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// A key press. `vk` and `scan` are carried for `win32-input-mode` (Phase 3) and ignored here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub mods: Modifiers,
    pub vk: u16,
    pub scan: u16,
}

/// Terminal modes that change how keys are encoded.
// The four independent DEC/xterm mode flags are the public contract (see the Phase 1-2 brief).
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InputModes {
    pub app_cursor: bool,
    pub app_keypad: bool,
    pub bracketed_paste: bool,
    pub newline_mode: bool,
}

/// Encodes a key press into the bytes to write to the PTY, or `None` when the key has no encoding.
#[must_use]
pub fn encode_key(ev: &KeyEvent, modes: InputModes) -> Option<Vec<u8>> {
    let held = ev.mods;
    let param = modifier_param(held);
    // xterm: the modifier parameter is only sent when at least one modifier is held.
    let modded = param > 1;
    let out = match ev.key {
        Key::Char(c) => {
            let ctrl_byte = if held.ctrl { control_byte(c) } else { None };
            let body = ctrl_byte.map_or_else(
                || {
                    let mut buf = [0u8; 4];
                    c.encode_utf8(&mut buf).as_bytes().to_vec()
                },
                |b| vec![b],
            );
            alt_prefixed(held.alt, body)
        }
        Key::Enter => {
            let eol: &[u8] = if modes.newline_mode && !held.shift {
                b"\r\n"
            } else {
                b"\r"
            };
            alt_prefixed(held.alt, eol.to_vec())
        }
        Key::Tab => {
            if !held.shift {
                alt_prefixed(held.alt, vec![b'\t'])
            } else if held.ctrl || held.alt {
                csi_param(b'Z', param)
            } else {
                vec![ESC, b'[', b'Z']
            }
        }
        Key::Backspace => {
            let byte = if held.ctrl { 0x08 } else { 0x7f };
            alt_prefixed(held.alt, vec![byte])
        }
        Key::Escape => alt_prefixed(held.alt, vec![ESC]),
        Key::Up => cursor_key(b'A', param, modded, modes),
        Key::Down => cursor_key(b'B', param, modded, modes),
        Key::Right => cursor_key(b'C', param, modded, modes),
        Key::Left => cursor_key(b'D', param, modded, modes),
        Key::Home => cursor_key(b'H', param, modded, modes),
        Key::End => cursor_key(b'F', param, modded, modes),
        Key::Insert => tilde_key(2, param, modded),
        Key::Delete => tilde_key(3, param, modded),
        Key::PageUp => tilde_key(5, param, modded),
        Key::PageDown => tilde_key(6, param, modded),
        Key::F(n @ 1..=4) => {
            let final_byte = b'P' + (n - 1);
            if modded {
                csi_param(final_byte, param)
            } else {
                vec![ESC, b'O', final_byte]
            }
        }
        Key::F(n @ 5..=12) => {
            const CODES: [u8; 8] = [15, 17, 18, 19, 20, 21, 23, 24];
            tilde_key(CODES[usize::from(n - 5)], param, modded)
        }
        Key::F(_) => return None,
    };
    Some(out)
}

/// xterm modifier parameter: `1 + shift + 2*alt + 4*ctrl`.
fn modifier_param(mods: Modifiers) -> u8 {
    1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl)
}

/// The C0 byte produced by Ctrl+`c`, if the xterm table defines one.
fn control_byte(c: char) -> Option<u8> {
    match c {
        'a'..='z' | 'A'..='Z' => u8::try_from(c.to_ascii_uppercase()).ok().map(|b| b & 0x1f),
        ' ' | '@' | '2' => Some(0x00),
        '[' => Some(0x1b),
        '\\' => Some(0x1c),
        ']' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' => Some(0x1f),
        _ => None,
    }
}

/// Prefixes `ESC` when Alt is held (meta-sends-escape).
fn alt_prefixed(alt: bool, body: Vec<u8>) -> Vec<u8> {
    if !alt {
        return body;
    }
    let mut out = Vec::with_capacity(body.len() + 1);
    out.push(ESC);
    out.extend(body);
    out
}

/// Appends a decimal number (at most three digits) without allocating.
fn push_decimal(out: &mut Vec<u8>, n: u8) {
    if n >= 100 {
        out.push(b'0' + n / 100);
    }
    if n >= 10 {
        out.push(b'0' + (n / 10) % 10);
    }
    out.push(b'0' + n % 10);
}

/// `CSI 1 ; m <final>`, the modified form of cursor and function keys.
fn csi_param(final_byte: u8, param: u8) -> Vec<u8> {
    let mut out = vec![ESC, b'[', b'1', b';'];
    push_decimal(&mut out, param);
    out.push(final_byte);
    out
}

/// Arrows, Home and End: `CSI X` / `SS3 X` plain, `CSI 1 ; m X` when modified.
fn cursor_key(final_byte: u8, param: u8, modded: bool, modes: InputModes) -> Vec<u8> {
    if modded {
        csi_param(final_byte, param)
    } else if modes.app_cursor {
        vec![ESC, b'O', final_byte]
    } else {
        vec![ESC, b'[', final_byte]
    }
}

/// `CSI n ~` for editing and function keys, `CSI n ; m ~` when modified.
fn tilde_key(n: u8, param: u8, modded: bool) -> Vec<u8> {
    let mut out = vec![ESC, b'['];
    push_decimal(&mut out, n);
    if modded {
        out.push(b';');
        push_decimal(&mut out, param);
    }
    out.push(b'~');
    out
}
