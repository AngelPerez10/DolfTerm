//! The program that has the console of a session, which another one can take over.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dolf_conpty::ProcessHandle;

/// The program in the console, or the last one it had.
pub(crate) struct Running(Mutex<(u32, Arc<ProcessHandle>)>);

impl Running {
    pub(crate) fn new(pid: u32, process: Arc<ProcessHandle>) -> Running {
        Running(Mutex::new((pid, process)))
    }

    /// Another program took the console over.
    pub(crate) fn set(&self, pid: u32, process: Arc<ProcessHandle>) {
        *self.guard() = (pid, process);
    }

    pub(crate) fn pid(&self) -> u32 {
        self.guard().0
    }

    pub(crate) fn process(&self) -> Arc<ProcessHandle> {
        Arc::clone(&self.guard().1)
    }

    fn guard(&self) -> MutexGuard<'_, (u32, Arc<ProcessHandle>)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
