//! Integration tests of `dolf-window`.
//!
//! Every test creates its own hidden window and runs `run()` on its own thread (windows have
//! thread affinity). Input is simulated only with `PostMessageW`/`SendMessageW` to a window this
//! process owns (checked before every send); nothing injects global input. Every test is bounded
//! by a watchdog that posts a timeout marker, so a broken loop fails instead of hanging.
#![allow(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod access;
mod access_text;
mod chrome;
mod frame;
mod ime;
mod keyboard;
mod lifetime;
mod modal;
mod mouse;
mod size;
mod support;
mod waking;
