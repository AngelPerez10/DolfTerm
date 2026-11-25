//! Cross-thread wake-up of the run loop.

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// The message a [`Waker`] posts.
pub(crate) const WM_WAKE: u32 = WM_APP;

/// State shared between a window and its wakers.
#[derive(Debug, Default)]
pub(crate) struct WakeShared {
    hwnd: AtomicIsize,
    /// The window exists (set after creation, cleared on `WM_DESTROY`).
    alive: AtomicBool,
    /// A `WM_WAKE` is in the queue and not yet handled: further wakes coalesce into it.
    pending: AtomicBool,
}

impl WakeShared {
    pub(crate) fn attach(&self, hwnd: isize) {
        self.hwnd.store(hwnd, Ordering::SeqCst);
        self.alive.store(true, Ordering::SeqCst);
    }

    pub(crate) fn detach(&self) {
        self.alive.store(false, Ordering::SeqCst);
    }

    /// Called by the window procedure when it takes a `WM_WAKE` off the queue, before the app
    /// sees the `Wake`, so a wake during the app's handling posts a new message.
    pub(crate) fn clear_pending(&self) {
        self.pending.store(false, Ordering::SeqCst);
    }
}

/// Wakes the window's run loop from any thread; the loop delivers [`crate::WindowEvent::Wake`].
///
/// Wakes coalesce: any number of calls before the loop runs again yield a single `Wake`.
#[derive(Debug, Clone)]
pub struct Waker {
    shared: Arc<WakeShared>,
}

impl Waker {
    pub(crate) fn new(shared: Arc<WakeShared>) -> Self {
        Self { shared }
    }

    /// Posts a wake-up to the window. Does nothing once the window has been destroyed.
    ///
    /// Between the liveness check and the post the window may be destroyed and its handle reused
    /// by another window; that window then receives a stray `WM_APP`, which is harmless.
    pub fn wake(&self) {
        if !self.shared.alive.load(Ordering::SeqCst)
            || self.shared.pending.swap(true, Ordering::SeqCst)
        {
            return;
        }
        let hwnd = HWND(self.shared.hwnd.load(Ordering::SeqCst) as *mut c_void);
        // SAFETY: PostMessageW takes any handle value; a stale one only makes it fail. The
        // message carries no pointers.
        if unsafe { PostMessageW(Some(hwnd), WM_WAKE, WPARAM(0), LPARAM(0)) }.is_err() {
            // Not queued (window gone or queue full): let the next wake try again.
            self.shared.pending.store(false, Ordering::SeqCst);
        }
    }
}
