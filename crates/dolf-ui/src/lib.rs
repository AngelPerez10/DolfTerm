//! Safe UI logic of `DolfTerm`: key translation, grid layout and terminal pane state.
//! No GPU, windows or sessions live here.
#![forbid(unsafe_code)]

mod composition;
mod keys;
mod layout;
mod pane;
mod paste;
mod pointer;
mod shortcuts;
mod win32_keys;

pub use composition::{Composition, overlay_composition};
pub use keys::KeyTranslator;
pub use layout::{CellHit, cell_at, grid_for, padding_px};
pub use pane::TerminalPane;
pub use paste::{MAX_PASTE_BYTES, PREVIEW_CHARS, PREVIEW_LINES, PastePlan, plan_paste};
pub use pointer::{PointerAction, PointerContext, PointerController};
pub use shortcuts::{Command, shortcut};
pub use win32_keys::Win32KeyTranslator;
