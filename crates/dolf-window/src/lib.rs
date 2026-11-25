//! Win32 window, raw input events, cross-thread waker and an idle-free run loop.
// unsafe is permitted in this crate only; see ARCHITECTURE.md section 9.
#![allow(unsafe_code)]

mod events;
mod run;
mod waker;
mod window;

pub use events::{Control, KeyInput, KeyMods, WindowEvent};
pub use run::{App, run};
pub use waker::Waker;
pub use window::{Window, WindowError, WindowOptions, show_error};
