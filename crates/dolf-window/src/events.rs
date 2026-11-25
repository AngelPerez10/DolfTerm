//! Raw window events and the loop control the app returns.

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

/// A key press (`WM_KEYDOWN`/`WM_SYSKEYDOWN`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyInput {
    /// Virtual-key code.
    pub vk: u16,
    /// Hardware scan code (bits 16-23 of lParam, without the extended-key flag).
    pub scan: u16,
    pub mods: KeyMods,
    /// The key was already down (auto-repeat).
    pub repeat: bool,
    /// The character of the key with only Shift applied (for Ctrl/Alt+letter), computed without
    /// touching the dead-key state; `None` for keys without one and for dead keys.
    pub base_char: Option<char>,
}

/// An event of the window, delivered to [`crate::App::event`] by [`crate::run`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowEvent {
    Key(KeyInput),
    /// A character from `WM_CHAR`/`WM_SYSCHAR`, with UTF-16 surrogate pairs combined.
    Text(char),
    /// New client size in physical pixels (never sent for a minimise).
    Resized {
        width_px: u32,
        height_px: u32,
    },
    Minimized,
    /// The window moved to a monitor with this DPI; the suggested rectangle is already applied.
    DpiChanged {
        dpi: u32,
    },
    Focus(bool),
    /// The user asked to close (X button, Alt+F4); the window lives on until `Control::Exit`.
    CloseRequested,
    /// One or more [`crate::Waker::wake`] calls since the last `Wake`.
    Wake,
    /// The registered `"DolfTerm.MetricsMark"` message, with its wParam.
    Marker(u32),
}

/// What the run loop does after the app handled an event or a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// Nothing to draw: wait for the next message.
    Idle,
    /// Draw a frame as soon as the app's frame waitable (if any) allows.
    Redraw,
    /// Destroy the window and return from `run`.
    Exit,
}

/// Events queued by the window procedure until the app takes them.
#[derive(Debug, Default)]
pub(crate) struct EventQueue {
    events: std::collections::VecDeque<WindowEvent>,
}

impl EventQueue {
    /// Queues `event`. Several undelivered wakes reach the app as one, and a `Resized` that
    /// follows another replaces it (only the latest size matters).
    pub(crate) fn push(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::Wake if self.events.contains(&WindowEvent::Wake) => {}
            WindowEvent::Resized { .. }
                if matches!(self.events.back(), Some(WindowEvent::Resized { .. })) =>
            {
                if let Some(last) = self.events.back_mut() {
                    *last = event;
                }
            }
            _ => self.events.push_back(event),
        }
    }

    pub(crate) fn pop(&mut self) -> Option<WindowEvent> {
        self.events.pop_front()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.events.clear();
    }
}

/// Combines UTF-16 code units from consecutive `WM_CHAR` messages into characters.
#[derive(Debug, Default)]
pub(crate) struct Utf16Decoder {
    high: Option<u16>,
}

impl Utf16Decoder {
    /// Feeds one code unit; returns a character once one is complete. Unpaired surrogates are
    /// dropped (a high surrogate followed by a non-surrogate yields only the latter).
    pub(crate) fn push(&mut self, unit: u16) -> Option<char> {
        match unit {
            0xD800..=0xDBFF => {
                self.high = Some(unit);
                None
            }
            0xDC00..=0xDFFF => {
                let high = self.high.take()?;
                char::decode_utf16([high, unit]).next()?.ok()
            }
            _ => {
                self.high = None;
                char::from_u32(u32::from(unit))
            }
        }
    }
}

/// The low 16 bits of a message parameter (`LOWORD`).
pub(crate) fn low_word(v: usize) -> u16 {
    #[allow(clippy::cast_possible_truncation)]
    let w = (v & 0xFFFF) as u16;
    w
}

/// The fields of a key message's lParam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyLparam {
    pub(crate) scan: u16,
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
            alt_context: bits & (1 << 29) != 0,
            repeat: bits & (1 << 30) != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{KeyLparam, KeyMods, Utf16Decoder, WindowEvent};

    #[test]
    fn decoder_combines_pairs_and_drops_lone_surrogates() {
        let mut d = Utf16Decoder::default();
        assert_eq!(d.push(0x61), Some('a'));
        assert_eq!(d.push(0xD83D), None);
        assert_eq!(d.push(0xDE00), Some('😀'));
        assert_eq!(d.push(0xDE00), None);
        assert_eq!(d.push(0xD83D), None);
        assert_eq!(d.push(0x62), Some('b'));
        assert_eq!(d.push(0xDE00), None, "the high surrogate was discarded");
        assert_eq!(d.push(0xD83D), None);
        assert_eq!(d.push(0xD83D), None, "a second high replaces the first");
        assert_eq!(d.push(0xDE00), Some('😀'));
    }

    #[test]
    fn consecutive_resizes_coalesce_and_wakes_dedupe() {
        let mut q = super::EventQueue::default();
        for i in 1..=5 {
            q.push(WindowEvent::Resized {
                width_px: i,
                height_px: i,
            });
        }
        q.push(WindowEvent::Wake);
        q.push(WindowEvent::Resized {
            width_px: 9,
            height_px: 9,
        });
        q.push(WindowEvent::Wake);
        assert_eq!(
            q.pop(),
            Some(WindowEvent::Resized {
                width_px: 5,
                height_px: 5
            })
        );
        assert_eq!(q.pop(), Some(WindowEvent::Wake));
        assert_eq!(
            q.pop(),
            Some(WindowEvent::Resized {
                width_px: 9,
                height_px: 9
            })
        );
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn lparam_fields() {
        let p = KeyLparam::parse(1 | (0x4B << 16) | (1 << 24) | (1 << 29) | (1 << 30));
        assert_eq!(
            p,
            KeyLparam {
                scan: 0x4B,
                alt_context: true,
                repeat: true
            }
        );
        let p = KeyLparam::parse(1 | (0x1E << 16));
        assert!(!p.alt_context && !p.repeat);
    }

    #[test]
    fn alt_gr_clears_ctrl_and_alt() {
        let m = KeyMods::resolve(true, true, true, true);
        assert_eq!(
            m,
            KeyMods {
                shift: true,
                ctrl: false,
                alt: false,
                alt_gr: true
            }
        );
        let m = KeyMods::resolve(false, true, true, false);
        assert!(m.ctrl && m.alt && !m.alt_gr);
    }
}
