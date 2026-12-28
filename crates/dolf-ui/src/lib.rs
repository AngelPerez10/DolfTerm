//! Safe UI logic of `DolfTerm`: key translation, grid layout, terminal pane state and the window
//! chrome (layout, hit testing and drawing onto a `Canvas`).
//! No GPU, windows or sessions live here.
#![forbid(unsafe_code)]

pub mod chrome;
mod composition;
mod keys;
mod layout;
mod pane;
mod panes;
mod paste;
mod pointer;
mod shortcuts;
mod text_field;
pub mod views;
mod win32_keys;

pub use chrome::{
    AGENTS, ChromeHit, ChromeLayout, ChromeState, RowStatus, SessionRow, SidebarParts, SidebarView,
    TabKind, TabView, display_title, draw_sidebar, draw_title_bar, group_rows, relative_age,
    tab_label,
};
pub use composition::{Composition, overlay_composition};
pub use keys::KeyTranslator;
pub use layout::{CellHit, cell_at, grid_for, padding_px};
pub use pane::TerminalPane;
pub use panes::{
    FocusDir, MAX_PANES, MIN_COLS, MIN_ROWS, PaneHit, PaneId, PaneLayout, PaneTree, Separator,
    SplitDir,
};
pub use paste::{MAX_PASTE_BYTES, PREVIEW_CHARS, PREVIEW_LINES, PastePlan, plan_paste};
pub use pointer::{PointerAction, PointerContext, PointerController};
pub use shortcuts::{Command, pane_chord, shortcut, tab_chord};
pub use text_field::{FieldKey, FieldLayout, FieldPaint, TextField};
pub use views::{NewSessionHit, NewSessionLayout, NewSessionModel, draw_new_session};
pub use win32_keys::Win32KeyTranslator;
