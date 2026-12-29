//! End-to-end tests of the interface for assistive technology (ARCHITECTURE.md §4.20): a real UI
//! Automation client, in place of a screen reader, reads `dolfterm.exe` and works with it.
#![cfg(debug_assertions)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod life;
mod read;
mod terminals;
mod text;
mod views;

#[path = "../common/mod.rs"]
mod common;
