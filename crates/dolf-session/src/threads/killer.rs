//! The thread that ends a child that does not exit on its own.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::{self, JoinHandle};

use dolf_conpty::ProcessHandle;

use super::shared::Shared;
use crate::session::CLOSE_GRACE;

const KILLER_STACK: usize = 64 * 1024;

/// Spawns `dolf-killer-<id>`; if the thread cannot be created, does its job inline (still
/// bounded by [`CLOSE_GRACE`]) and returns `None`.
pub(super) fn spawn_killer(
    shared: &Arc<Shared>,
    process: &Arc<ProcessHandle>,
) -> Option<JoinHandle<()>> {
    let (s, p) = (Arc::clone(shared), Arc::clone(process));
    let spawned = thread::Builder::new()
        .name(format!("dolf-killer-{}", shared.id.0))
        .stack_size(KILLER_STACK)
        .spawn(move || kill_after_grace(&s, &p));
    match spawned {
        Ok(handle) => Some(handle),
        Err(err) => {
            tracing::warn!(
                session = shared.id.0,
                code = err.raw_os_error(),
                "killer thread spawn failed; waiting inline"
            );
            kill_after_grace(shared, process);
            None
        }
    }
}

fn kill_after_grace(shared: &Shared, process: &ProcessHandle) {
    if let Ok(Some(_)) = process.wait(Some(CLOSE_GRACE)) {
        return;
    }
    // Flag first: once the process dies, every observer of its exit must see `killed`.
    shared.killed.store(true, Ordering::SeqCst);
    match process.terminate(1) {
        Ok(()) => tracing::debug!(session = shared.id.0, "process terminated after grace"),
        Err(err) => tracing::warn!(session = shared.id.0, error = %err, "terminate failed"),
    }
}
