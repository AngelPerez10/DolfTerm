//! VT emulation on top of `alacritty_terminal`: grid, scrollback, search, selection, key and paste encoding, abuse protection and OSC 52 policy. No Windows dependencies.
#![forbid(unsafe_code)]

mod handover;
mod history;
mod input;
mod listener;
mod mouse;
mod numbering;
mod osc_guard;
mod page;
mod palette;
mod paste;
mod render;
mod sanitize;
mod search;
mod terminal;
mod win32_input;

pub use history::{
    GridPoint, MAX_SEARCH_PATTERN_BYTES, Scroll, SearchDirection, SearchError, SelectionKind, Side,
    TextRange,
};
pub use input::{InputModes, Key, KeyEvent, Modifiers, encode_key};
pub use mouse::{
    MouseButton, MouseEncoding, MouseEventKind, MouseModes, MouseReport, MouseTracking,
    encode_focus, encode_mouse,
};
pub use osc_guard::{MAX_OSC_BYTES, Progress, ProgressReport, ShellReport};
pub use page::{Page, PageLine};
pub use paste::encode_paste;
pub use render::{CellFlags, CursorShape, RenderCell, RenderCursor, RenderFrame, Rgb};
pub use sanitize::{MAX_TITLE_CHARS, is_hidden};
pub use search::{
    LiteralPattern, MAX_LITERAL_CHARS, MAX_SEARCH_MATCHES, MatchPoint, SearchScan, TextMatch,
};
pub use terminal::{
    ClipboardPolicy, CursorPos, GridSize, MAX_COLS, MAX_RESPONSE_BYTES_PER_ADVANCE, MAX_ROWS,
    MAX_SCROLLBACK_LINES, MIN_TERM_COLS, Terminal, TerminalConfig, TerminalEvent,
};
pub use win32_input::{
    CAPSLOCK_ON, ENHANCED_KEY, LEFT_ALT_PRESSED, LEFT_CTRL_PRESSED, NUMLOCK_ON, RIGHT_ALT_PRESSED,
    RIGHT_CTRL_PRESSED, SCROLLLOCK_ON, SHIFT_PRESSED, Win32Key, encode_win32_key,
};
