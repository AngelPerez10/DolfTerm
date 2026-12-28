//! End-to-end tests of `dolfterm.exe`: each launches the real binary with a temporary
//! `--config` (Command Prompt) and drives it only through `ui_probe` posts to its own window.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod agents;
mod ask;
mod chrome;
mod input;
mod launch;
mod new_session;
mod project;
mod support;
mod tabs;
mod usage;

#[path = "../common/mod.rs"]
mod common;

mod panes;
