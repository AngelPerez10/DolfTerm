//! Mouse and focus reporting: stateless xterm encoders for modes 1000/1002/1003, 1005/1006 and 1004.

use crate::input::Modifiers;

/// Which mouse events the application asked to receive (DECSET 1000 / 1002 / 1003).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseTracking {
    #[default]
    Off,
    /// Press, release and wheel.
    Click,
    /// `Click` plus motion while a button is held.
    Drag,
    /// Every motion.
    Motion,
}

/// How a report is written (default X10 bytes, DECSET 1005 or DECSET 1006).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseEncoding {
    #[default]
    Default,
    Utf8,
    Sgr,
}

/// Mouse-related terminal modes as currently set by the application.
// Independent mode flags are the public contract.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MouseModes {
    pub tracking: MouseTracking,
    pub encoding: MouseEncoding,
    pub alternate_scroll: bool,
    pub alt_screen: bool,
    pub focus_events: bool,
}

/// The button of a mouse event; `None` is motion with no button held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    None,
}

/// What happened to the button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEventKind {
    Press,
    Release,
    Motion,
}

/// A mouse event to report; `col` and `row` are screen cells, 0-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseReport {
    pub button: MouseButton,
    pub kind: MouseEventKind,
    pub col: u16,
    pub row: u16,
    pub mods: Modifiers,
}

/// Largest encodable `32 + coordinate + 1` in the default and UTF-8 encodings.
const DEFAULT_LIMIT: u32 = 255;
const UTF8_LIMIT: u32 = 2015;

/// Encodes a mouse event, or `None` when the active tracking mode does not report it.
#[must_use]
pub fn encode_mouse(r: &MouseReport, modes: MouseModes) -> Option<Vec<u8>> {
    let wheel = matches!(r.button, MouseButton::WheelUp | MouseButton::WheelDown);
    match modes.tracking {
        MouseTracking::Off => return None,
        MouseTracking::Click => {
            if r.kind == MouseEventKind::Motion {
                return None;
            }
        }
        MouseTracking::Drag => {
            if r.kind == MouseEventKind::Motion && r.button == MouseButton::None {
                return None;
            }
        }
        MouseTracking::Motion => {}
    }
    if wheel && r.kind != MouseEventKind::Press {
        return None;
    }
    let sgr = modes.encoding == MouseEncoding::Sgr;
    let release = r.kind == MouseEventKind::Release;
    let base: u32 = match r.button {
        // A release without SGR carries no button identity.
        _ if release && !sgr => 3,
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
        // Bare motion: "no button" is code 3.
        MouseButton::None => 3,
    };
    let code =
        base + if r.kind == MouseEventKind::Motion {
            32
        } else {
            0
        } + if r.mods.shift { 4 } else { 0 }
            + if r.mods.alt { 8 } else { 0 }
            + if r.mods.ctrl { 16 } else { 0 };
    let col = u32::from(r.col) + 1;
    let row = u32::from(r.row) + 1;

    if sgr {
        let fin = if release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{col};{row}{fin}").into_bytes());
    }
    let limit = if modes.encoding == MouseEncoding::Utf8 {
        UTF8_LIMIT
    } else {
        DEFAULT_LIMIT
    };
    let (vb, vc, vr) = (32 + code, 32 + col, 32 + row);
    if vb > limit || vc > limit || vr > limit {
        return None;
    }
    let mut out = vec![0x1b, b'[', b'M'];
    for v in [vb, vc, vr] {
        let ch = char::from_u32(v)?;
        if modes.encoding == MouseEncoding::Utf8 {
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        } else {
            out.push(u8::try_from(v).ok()?);
        }
    }
    Some(out)
}

/// Encodes a focus change (`CSI I` / `CSI O`), or `None` when focus reporting is off.
#[must_use]
pub fn encode_focus(focused: bool, modes: MouseModes) -> Option<&'static [u8]> {
    if !modes.focus_events {
        return None;
    }
    Some(if focused { b"\x1b[I" } else { b"\x1b[O" })
}
