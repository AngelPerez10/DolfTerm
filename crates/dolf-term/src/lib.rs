//! VT emulation on top of `alacritty_terminal`: grid, scrollback, search, selection, key and paste encoding, abuse protection and OSC 52 policy. No Windows dependencies.
#![forbid(unsafe_code)]

mod listener;
mod palette;
mod terminal;

pub use terminal::{ClipboardPolicy, CursorPos, GridSize, Terminal, TerminalConfig, TerminalEvent};
