//! UI canvas (Direct2D) tests on WARP: primitives, DPI scaling, ellipsis trimming, drawing over
//! the grid and the bounded text layout cache.
//!
//! `DOLF_UPDATE_GOLDENS=1` rewrites `tests/golden/ui_*.png`; otherwise every image is compared
//! with its golden with a per-channel tolerance of 8 and at most 0.5 % bad pixels (as
//! `tests/grid.rs`).
#![allow(clippy::unwrap_used)]

#[path = "../common/golden.rs"]
mod golden;

mod frame;
mod support;
mod text;
