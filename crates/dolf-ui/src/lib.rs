//! Safe UI logic of `DolfTerm`: key translation, grid layout and terminal pane state.
//! No GPU, windows or sessions live here.
#![forbid(unsafe_code)]

mod keys;
mod layout;
mod pane;

pub use keys::KeyTranslator;
pub use layout::{grid_for, padding_px};
pub use pane::TerminalPane;
