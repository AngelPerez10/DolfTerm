//! Safe `ConPTY` wrapper: pseudoconsole creation, process launch, pipes, resize, exit wait and orderly close.

// unsafe is permitted in this crate only; see ARCHITECTURE.md section 9.
#![allow(unsafe_code)]
