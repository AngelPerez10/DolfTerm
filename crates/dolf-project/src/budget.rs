//! What a reading may still spend.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::Limits;
use crate::error::{Error, Result};

pub(crate) struct Budget<'a> {
    stop: &'a AtomicBool,
    until: Option<Instant>,
    bytes: Cell<u64>,
}

impl<'a> Budget<'a> {
    pub(crate) fn new(limits: &Limits, stop: &'a AtomicBool) -> Self {
        Self {
            stop,
            until: Instant::now().checked_add(limits.time),
            bytes: Cell::new(limits.bytes),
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

    pub(crate) fn bytes_left(&self) -> u64 {
        self.bytes.get()
    }

    /// Takes `bytes` out of what may be compared.
    pub(crate) fn spend(&self, bytes: u64) -> Result<()> {
        let left = self.bytes.get().checked_sub(bytes);
        self.bytes.set(left.unwrap_or(0));
        left.map(|_| ()).ok_or(Error::TooLong)
    }
}
