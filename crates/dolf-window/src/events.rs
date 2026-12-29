//! Raw window events and the loop control the app returns.

mod keys;
mod queue;

pub(crate) use keys::{ControlKeys, KeyLparam};
pub use keys::{KeyInput, KeyMods};
pub(crate) use queue::{EventQueue, Utf16Decoder};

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
/// and `ImeCommit` print only how many characters they carry, and `Key`/`KeyUp` and `Access` use
/// the redacting `Debug` of [`KeyInput`] and [`crate::AccessRequest`].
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
    /// While the user moves it, the window began to cover part of a second display. At most once
    /// per move, and before [`WindowEvent::DpiChanged`], which comes halfway through.
    SecondDisplay,
    /// A move or resize by the user ended (`WM_EXITSIZEMOVE`).
    MoveEnded {
        /// The window ended on another display.
        crossed: bool,
    },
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
    /// A UI Automation client asked for the window for the first time: from now on the app
    /// describes its interface with [`crate::Window::publish_access`].
    AccessStarted,
    /// A UI Automation client asks for something to be done. It is a click of a user who does not
    /// see the window, or a message of any other program: the app treats it as a click (S20, S31).
    Access(crate::AccessRequest),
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
            Self::SecondDisplay => f.write_str("SecondDisplay"),
            Self::MoveEnded { crossed } => f
                .debug_struct("MoveEnded")
                .field("crossed", crossed)
                .finish(),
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
            Self::AccessStarted => f.write_str("AccessStarted"),
            Self::Access(request) => f.debug_tuple("Access").field(request).finish(),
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

/// The low 16 bits of a message parameter (`LOWORD`).
pub(crate) fn low_word(v: usize) -> u16 {
    #[allow(clippy::cast_possible_truncation)]
    let w = (v & 0xFFFF) as u16;
    w
}

#[cfg(test)]
mod tests;
