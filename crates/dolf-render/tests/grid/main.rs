//! Grid renderer golden-image tests (WARP, `FontSpec::terminal(96)`).
//!
//! `DOLF_UPDATE_GOLDENS=1` rewrites `tests/golden/*.png`; otherwise every image is compared with
//! its golden with a per-channel tolerance of 8 and at most 0.5 % bad pixels.
#![allow(clippy::unwrap_used)]

#[path = "../common/golden.rs"]
mod golden;

mod boxes;
mod cursor;
mod panes;
mod support;
mod text;
