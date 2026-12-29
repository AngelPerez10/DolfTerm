//! Win32 window, raw input events, cross-thread waker and an idle-free run loop.
// unsafe is permitted in this crate only; see ARCHITECTURE.md section 9.
#![allow(unsafe_code)]

mod access;
mod chrome;
mod com;
mod dialog;
mod events;
mod folder_picker;
mod ime;
mod mouse;
mod run;
mod shortcut;
mod waker;
mod window;

pub use access::{
    AccessAction, AccessFocus, AccessId, AccessLine, AccessNode, AccessRect, AccessRequest,
    AccessRole, AccessSpot, AccessText, AccessValue,
};
pub use chrome::{CaptionButton, ChromeRegions, RectPx, ResizeCursor};
pub use dialog::{ask, show_error, show_info};
pub use events::{Control, KeyInput, KeyMods, MouseButton, MouseButtons, WindowEvent};
pub use ime::MAX_COMPOSITION_CHARS;
pub use mouse::WheelLines;
pub use run::{App, run};
pub use shortcut::create_shortcut;
pub use waker::Waker;
pub use window::{Show, Window, WindowError, WindowOptions, wheel_scroll_lines};
