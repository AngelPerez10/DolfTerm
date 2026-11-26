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

/// A mouse button the window reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// The buttons pressed in this window and not yet released or cancelled (a press that began
/// over another window is not included).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MouseButtons {
    pub left: bool,
    pub middle: bool,
    pub right: bool,
}

impl MouseButtons {
    pub(crate) fn any(self) -> bool {
        self.left || self.middle || self.right
    }

    pub(crate) fn get(self, button: MouseButton) -> bool {
        match button {
            MouseButton::Left => self.left,
            MouseButton::Middle => self.middle,
            MouseButton::Right => self.right,
        }
    }

    pub(crate) fn set(&mut self, button: MouseButton, down: bool) {
        match button {
            MouseButton::Left => self.left = down,
            MouseButton::Middle => self.middle = down,
            MouseButton::Right => self.right = down,
        }
    }
}

/// An event of the window, delivered to [`crate::App::event`] by [`crate::run`].
///
/// Mouse coordinates are physical pixels relative to the client area's top-left corner. While
/// a button is held the window has the mouse capture, so they can lie outside the client area
/// (negative or past its size).
///
/// Its `Debug` output never shows typed or composed text (D24, S13): `Text`, `ImeComposition`
/// and `ImeCommit` print only how many characters they carry, and `Key`/`KeyUp` use the
/// redacting `Debug` of [`KeyInput`].
#[derive(Clone, PartialEq, Eq)]
pub enum WindowEvent {
    Key(KeyInput),
    /// A key release; `repeat` is always `false`.
    KeyUp(KeyInput),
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
    /// The registered `"DolfTerm.TestCommand"` message, with its wParam. Only debug builds
    /// whose window was created with `WindowOptions::test_commands` send it.
    TestCommand(u32),
    /// A button was pressed. `clicks` is 1, 2 or 3: presses of the same button within the
    /// system double-click time and rectangle count up, and a fourth starts again at 1.
    MouseDown {
        button: MouseButton,
        x: i32,
        y: i32,
        mods: KeyMods,
        clicks: u8,
    },
    /// A button pressed in this window was released (unmatched releases are not reported).
    MouseUp {
        button: MouseButton,
        x: i32,
        y: i32,
        mods: KeyMods,
    },
    /// The pointer moved; while a drag holds the pointer outside the client area this repeats
    /// every 50 ms with the last position, so the app can auto-scroll.
    MouseMove {
        x: i32,
        y: i32,
        mods: KeyMods,
        buttons: MouseButtons,
    },
    /// The wheel turned by `delta` (`WHEEL_DELTA` = 120 per notch, positive away from the user,
    /// i.e. up), with the pointer at (`x`, `y`) in client coordinates.
    Wheel {
        x: i32,
        y: i32,
        mods: KeyMods,
        delta: i16,
    },
    /// The mouse capture or the focus was lost with buttons held: every held button is
    /// released without a `MouseUp`.
    MouseCancel,
    /// The pointer left the client area (into the window's own title bar or frame, or out of
    /// the window); no `MouseMove` reports it. Sent once per stay of a real pointer in the
    /// client area.
    MouseLeave,
    /// The IME's provisional text changed: draw it at the cursor in place of the system
    /// composition window. `text` holds at most [`crate::MAX_COMPOSITION_CHARS`] characters
    /// (an empty one clears it) and `cursor` is the caret's position in it, in characters.
    /// Never send it to the session and never log it (S13).
    ImeComposition {
        text: String,
        cursor: usize,
    },
    /// The IME confirmed this text; it replaces the provisional text, which is gone.
    ImeCommit(String),
    /// The composition ended (confirmed or cancelled): clear any provisional text.
    ImeEnd,
    /// The caption button under the pointer changed (`None`: no button). Only windows with
    /// `custom_frame` send it, and only when it changes.
    CaptionHover(Option<crate::CaptionButton>),
    /// A caption button was pressed (`Some`) or the press ended (`None`: released, or the
    /// pointer left the title bar). Only windows with `custom_frame` send it.
    CaptionPressed(Option<crate::CaptionButton>),
    /// The window was maximized (`true`) or restored (`false`). Only windows with
    /// `custom_frame` send it, and only when it changes; it precedes the `Resized` it causes.
    Maximized(bool),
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

impl std::fmt::Debug for WindowEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Key(key) => f.debug_tuple("Key").field(key).finish(),
            Self::KeyUp(key) => f.debug_tuple("KeyUp").field(key).finish(),
            Self::Text(_) => f.debug_struct("Text").field("chars", &1).finish(),
            Self::Resized {
                width_px,
                height_px,
            } => f
                .debug_struct("Resized")
                .field("width_px", width_px)
                .field("height_px", height_px)
                .finish(),
            Self::Minimized => f.write_str("Minimized"),
            Self::DpiChanged { dpi } => f.debug_struct("DpiChanged").field("dpi", dpi).finish(),
            Self::Focus(focused) => f.debug_tuple("Focus").field(focused).finish(),
            Self::CloseRequested => f.write_str("CloseRequested"),
            Self::Wake => f.write_str("Wake"),
            Self::Marker(mark) => f.debug_tuple("Marker").field(mark).finish(),
            Self::TestCommand(cmd) => f.debug_tuple("TestCommand").field(cmd).finish(),
            Self::MouseDown {
                button,
                x,
                y,
                mods,
                clicks,
            } => f
                .debug_struct("MouseDown")
                .field("button", button)
                .field("x", x)
                .field("y", y)
                .field("mods", mods)
                .field("clicks", clicks)
                .finish(),
            Self::MouseUp { button, x, y, mods } => f
                .debug_struct("MouseUp")
                .field("button", button)
                .field("x", x)
                .field("y", y)
                .field("mods", mods)
                .finish(),
            Self::MouseMove {
                x,
                y,
                mods,
                buttons,
            } => f
                .debug_struct("MouseMove")
                .field("x", x)
                .field("y", y)
                .field("mods", mods)
                .field("buttons", buttons)
                .finish(),
            Self::Wheel { x, y, mods, delta } => f
                .debug_struct("Wheel")
                .field("x", x)
                .field("y", y)
                .field("mods", mods)
                .field("delta", delta)
                .finish(),
            Self::MouseCancel => f.write_str("MouseCancel"),
            Self::MouseLeave => f.write_str("MouseLeave"),
            Self::ImeComposition { text, cursor } => f
                .debug_struct("ImeComposition")
                .field("chars", &text.chars().count())
                .field("cursor", cursor)
                .finish(),
            Self::ImeCommit(text) => f
                .debug_struct("ImeCommit")
                .field("chars", &text.chars().count())
                .finish(),
            Self::ImeEnd => f.write_str("ImeEnd"),
            Self::CaptionHover(button) => f.debug_tuple("CaptionHover").field(button).finish(),
            Self::CaptionPressed(button) => f.debug_tuple("CaptionPressed").field(button).finish(),
            Self::Maximized(maximized) => f.debug_tuple("Maximized").field(maximized).finish(),
        }
    }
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
    /// Queues `event`. Several undelivered wakes reach the app as one, and a `Resized`,
    /// `MouseMove` or `ImeComposition` that follows another of its kind replaces it (only the
    /// latest matters).
    pub(crate) fn push(&mut self, event: WindowEvent) {
        if event == WindowEvent::Wake && self.events.contains(&WindowEvent::Wake) {
            return;
        }
        if let Some(last) = self.events.back_mut() {
            let replaces = matches!(
                (&event, &*last),
                (WindowEvent::Resized { .. }, WindowEvent::Resized { .. })
                    | (WindowEvent::MouseMove { .. }, WindowEvent::MouseMove { .. })
                    | (
                        WindowEvent::ImeComposition { .. },
                        WindowEvent::ImeComposition { .. }
                    )
            );
            if replaces {
                *last = event;
                return;
            }
        }
        self.events.push_back(event);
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

#[cfg(test)]
mod tests {
    use super::{
        ControlKeys, KeyInput, KeyLparam, KeyMods, MouseButton, MouseButtons, Utf16Decoder,
        WindowEvent,
    };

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
    fn consecutive_moves_coalesce() {
        let mv = |x| WindowEvent::MouseMove {
            x,
            y: 0,
            mods: KeyMods::default(),
            buttons: MouseButtons::default(),
        };
        let mut q = super::EventQueue::default();
        q.push(mv(1));
        q.push(mv(2));
        assert_eq!(q.pop(), Some(mv(2)));
        assert_eq!(q.pop(), None);

        let down = WindowEvent::MouseDown {
            button: MouseButton::Left,
            x: 3,
            y: 0,
            mods: KeyMods::default(),
            clicks: 1,
        };
        q.push(mv(1));
        q.push(down.clone());
        q.push(mv(4));
        assert_eq!(q.pop(), Some(mv(1)));
        assert_eq!(q.pop(), Some(down));
        assert_eq!(q.pop(), Some(mv(4)));
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn lparam_fields() {
        let p = KeyLparam::parse(1 | (0x4B << 16) | (1 << 24) | (1 << 29) | (1 << 30));
        assert_eq!(
            p,
            KeyLparam {
                scan: 0x4B,
                extended: true,
                alt_context: true,
                repeat: true
            }
        );
        let p = KeyLparam::parse(1 | (0x1E << 16));
        assert!(!p.alt_context && !p.repeat && !p.extended);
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

    #[test]
    fn control_mask_matches_the_console() {
        assert_eq!(ControlKeys::default().mask(), 0);
        let all = ControlKeys {
            right_alt: true,
            left_alt: true,
            right_ctrl: true,
            left_ctrl: true,
            shift: true,
            num_lock: true,
            scroll_lock: true,
            caps_lock: true,
            extended: true,
        };
        assert_eq!(all.mask(), 0x1FF);
        let enhanced = ControlKeys {
            extended: true,
            ..ControlKeys::default()
        };
        assert_eq!(enhanced.mask(), 0x100);
    }

    #[test]
    fn alt_gr_reports_right_alt_and_left_ctrl() {
        // Windows reports AltGr as Right Alt plus a synthesised Left Ctrl, and so does the
        // console's dwControlKeyState.
        let alt_gr = ControlKeys {
            right_alt: true,
            left_ctrl: true,
            ..ControlKeys::default()
        };
        assert_eq!(alt_gr.mask(), 0x01 | 0x08);
    }

    #[test]
    fn debug_never_shows_typed_or_composed_text() {
        let events = [
            WindowEvent::ImeComposition {
                text: "secretkana".to_owned(),
                cursor: 3,
            },
            WindowEvent::ImeCommit("secret\u{306b}".to_owned()),
            WindowEvent::Text('Q'),
        ];
        let shown: Vec<String> = events.iter().map(|e| format!("{e:?}")).collect();
        assert_eq!(
            shown,
            [
                "ImeComposition { chars: 10, cursor: 3 }",
                "ImeCommit { chars: 7 }",
                "Text { chars: 1 }",
            ]
        );
        for s in &shown {
            assert!(!s.contains("secret") && !s.contains('Q'), "{s}");
        }
        assert_eq!(format!("{:?}", WindowEvent::ImeEnd), "ImeEnd");
        assert_eq!(
            format!("{:?}", WindowEvent::DpiChanged { dpi: 144 }),
            "DpiChanged { dpi: 144 }"
        );
        assert_eq!(
            format!(
                "{:?}",
                WindowEvent::CaptionHover(Some(crate::CaptionButton::Maximize))
            ),
            "CaptionHover(Some(Maximize))"
        );
        assert_eq!(
            format!("{:?}", WindowEvent::CaptionPressed(None)),
            "CaptionPressed(None)"
        );
        assert_eq!(
            format!("{:?}", WindowEvent::Maximized(true)),
            "Maximized(true)"
        );
    }

    #[test]
    fn key_debug_never_shows_the_character() {
        let key = KeyInput {
            vk: 0x51,
            scan: 0x10,
            mods: KeyMods::default(),
            repeat: false,
            base_char: Some('Q'),
            extended: false,
            control: 0x10,
            unicode: Some('Q'),
        };
        for shown in [
            format!("{:?}", WindowEvent::Key(key)),
            format!("{:?}", WindowEvent::KeyUp(key)),
        ] {
            assert!(!shown.contains('Q') && !shown.contains('\''), "{shown}");
            assert!(shown.contains("has_unicode: true"), "{shown}");
        }
    }

    #[test]
    fn consecutive_compositions_coalesce() {
        let comp = |text: &str| WindowEvent::ImeComposition {
            text: text.to_owned(),
            cursor: text.chars().count(),
        };
        let mut q = super::EventQueue::default();
        q.push(comp("k"));
        q.push(comp("ka"));
        q.push(WindowEvent::ImeCommit("か".to_owned()));
        q.push(comp("s"));
        q.push(WindowEvent::ImeEnd);
        assert_eq!(q.pop(), Some(comp("ka")));
        assert_eq!(q.pop(), Some(WindowEvent::ImeCommit("か".to_owned())));
        assert_eq!(q.pop(), Some(comp("s")));
        assert_eq!(q.pop(), Some(WindowEvent::ImeEnd));
        assert_eq!(q.pop(), None);
    }
}
