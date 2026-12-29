//! Safe UI logic of `DolfTerm`: key translation, grid layout, terminal pane state and the window
//! chrome (layout, hit testing and drawing onto a `Canvas`).
//! No GPU, windows or sessions live here.
#![forbid(unsafe_code)]

mod access;
pub mod chrome;
mod composition;
mod highlight;
mod keys;
mod layout;
mod pane;
mod pane_header;
mod panes;
mod paste;
mod pointer;
mod search_bar;
mod shortcuts;
mod text_field;
pub mod views;
mod win32_keys;

pub use access::{AccessTarget, AccessTree, PaneAccess};
pub use chrome::{
    AGENTS, ChromeAccess, ChromeHit, ChromeLayout, ChromeNow, ChromeState, FilterView, RowFilter,
    RowStatus, SessionRow, SidebarParts, SidebarView, StatusCounts, StatusFilter, TabKind, TabView,
    agent_label, chrome_name, display_title, draw_sidebar, draw_title_bar, draw_tooltip,
    group_rows, relative_age, tab_label,
};
pub use composition::{Composition, overlay_composition};
pub use highlight::overlay_matches;
pub use keys::KeyTranslator;
pub use layout::{CellHit, cell_at, grid_for, padding_px};
pub use pane::TerminalPane;
pub use pane_header::{
    ChangesView, HeaderButton, HeaderMode, HeaderPart, NoSplit, PaneHeader, ProjectView,
    draw_pane_header, header_button, header_hit,
};
pub use panes::{
    FocusDir, MAX_PANES, MIN_COLS, MIN_ROWS, PaneHit, PaneId, PaneLayout, PaneTree, Separator,
    SplitDir,
};
pub use paste::{MAX_PASTE_BYTES, PREVIEW_CHARS, PREVIEW_LINES, PastePlan, plan_paste};
pub use pointer::{PointerAction, PointerContext, PointerController};
pub use search_bar::{SearchBarLayout, SearchBarView, SearchHit, draw_search_bar, search_name};
pub use shortcuts::{Command, pane_chord, shortcut, tab_chord};
pub use text_field::{FieldKey, FieldLayout, FieldPaint, FieldView, TextField};
pub use views::{
    Menu, NewSessionHit, NewSessionLayout, NewSessionModel, OnEnter, Permissions, Problem,
    PromptState, START, draw_new_session,
};
pub use win32_keys::Win32KeyTranslator;
