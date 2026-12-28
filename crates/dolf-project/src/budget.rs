//! What a reading may still spend.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::Limits;
use crate::error::{Error, Result};

/// Memory for the index, the attributes and the folders of the commit, of a repository and of
/// the submodules that are open inside of it.
const MAX_MEMORY: usize = 128 * 1024 * 1024;
/// Things done between two looks at the clock, where each one takes less than a microsecond or
/// two.
const CHECK_EVERY: usize = 1024;

pub(crate) struct Budget<'a> {
    stop: &'a AtomicBool,
    until: Option<Instant>,
    bytes: Cell<u64>,
    memory: Cell<usize>,
}

impl<'a> Budget<'a> {
    pub(crate) fn new(limits: &Limits, stop: &'a AtomicBool) -> Self {
        Self {
            stop,
            until: Instant::now().checked_add(limits.time),
            bytes: Cell::new(limits.bytes),
            memory: Cell::new(MAX_MEMORY),
        }
    }

    /// Fails once the time is up or the reading was cancelled.
    pub(crate) fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        if self.until.is_some_and(|until| Instant::now() >= until) {
            return Err(Error::Late);
        }
        Ok(())
    }

    /// [`Budget::check`], but only once in a while: `n` is how many times it was called.
    pub(crate) fn check_some(&self, n: usize) -> Result<()> {
        if n.is_multiple_of(CHECK_EVERY) {
            self.check()
        } else {
            Ok(())
        }
    }

    pub(crate) fn bytes_left(&self) -> u64 {
        self.bytes.get()
    }

    /// Takes `bytes` out of what may be compared.
    pub(crate) fn spend(&self, bytes: u64) -> Result<()> {
        let left = self.bytes.get().checked_sub(bytes);
        self.bytes.set(left.unwrap_or(0));
        left.map(|_| ()).ok_or(Error::TooLong)
    }

    pub(crate) fn memory_left(&self) -> usize {
        self.memory.get()
    }

    /// Takes `bytes` out of the memory that is left, or nothing if there is not that much.
    pub(crate) fn hold(&self, bytes: usize) -> Result<()> {
        let left = self.memory.get().checked_sub(bytes);
        self.memory.set(left.ok_or(Error::TooLong)?);
        Ok(())
    }

    /// Gives back what [`Budget::hold`] took.
    pub(crate) fn release(&self, bytes: usize) {
        self.memory.set(self.memory.get().saturating_add(bytes));
    }
}

/// One that never ends.
#[cfg(test)]
pub(crate) fn endless() -> Budget<'static> {
    static NEVER: AtomicBool = AtomicBool::new(false);
    Budget {
        until: None,
        ..Budget::new(&Limits::default(), &NEVER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_comes_back_and_what_does_not_fit_takes_none() {
        let budget = endless();
        assert_eq!(budget.hold(MAX_MEMORY - 1), Ok(()));
        assert_eq!(budget.hold(2), Err(Error::TooLong));
        assert_eq!(budget.hold(1), Ok(()));
        budget.release(MAX_MEMORY);
        assert_eq!(budget.memory_left(), MAX_MEMORY);
    }
}
