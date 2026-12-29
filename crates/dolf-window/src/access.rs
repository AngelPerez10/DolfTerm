//! Accessibility: what UI Automation clients (screen readers, Voice Access, test tools) see of
//! the window and ask of it (ARCHITECTURE.md §4.20).
//!
//! The app draws its whole interface, so Windows knows nothing of it. The app describes it as a
//! flat list of [`AccessNode`]s and publishes it with [`crate::Window::publish_access`]; the COM
//! providers here answer the clients from the last list published:
//!
//! - `tree` is what is published, `diff` what changed from one list to the next, both without
//!   Win32;
//! - `shared` is what the window and the providers share: the last snapshot and the requests of
//!   the clients;
//! - `text` is what a terminal pane shows, by lines, words and characters, and `spoken` what of
//!   it is new and to be said aloud, both without Win32;
//! - `provider`, `element`, `patterns`, `text_provider` and `range` are the COM objects, `variants`
//!   their values;
//! - `events` tells the clients what changed, from the thread of `teller`;
//! - `host` is the window's side: `WM_GETOBJECT`, the requests and the shutdown.
//!
//! # Threads
//!
//! UI Automation calls the providers from its own threads, at any moment. They only read an
//! immutable snapshot (the lock is held to clone an `Arc`, never across a call to UI Automation
//! or to the window) and never touch the window's state. What a client asks to do is queued and
//! posted: it reaches the app as a [`crate::WindowEvent::Access`], in the window's thread and
//! after the call returned, where the app treats it as a click (S20, S31).
//!
//! # Nothing until somebody asks
//!
//! Until the first `WM_GETOBJECT` of a UI Automation client there is no provider and the app is
//! not asked to describe anything.
//!
//! Names and values are never logged (D24, S27): the `Debug` of every type here prints lengths.

mod diff;
mod element;
mod events;
mod host;
mod patterns;
mod provider;
mod range;
mod shared;
mod spoken;
mod teller;
mod text;
mod text_provider;
mod tree;
mod variants;

pub(crate) use host::{Access, MAX_REQUESTS, WM_ACCESS, asks_provider};
pub use text::{AccessLine, AccessSpot, AccessText};
pub use tree::{
    AccessAction, AccessFocus, AccessId, AccessNode, AccessRect, AccessRequest, AccessRole,
    AccessValue,
};

#[cfg(test)]
mod tests;
