//! What the window and the providers share: the last snapshot of the interface and the requests
//! of the clients.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{UIA_E_ELEMENTNOTAVAILABLE, UIA_E_TIMEOUT};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{HRESULT, Result};

use super::tree::{AccessNode, AccessRequest, Tree};

/// Tells the window that there are requests in the queue. It carries nothing.
pub(crate) const WM_ACCESS: u32 = WM_APP + 1;

/// Most requests waiting for the window's thread: a client that floods it is refused.
pub(crate) const MAX_REQUESTS: usize = 64;

/// The element of a provider is not in the interface any more.
pub(super) const NOT_AVAILABLE: HRESULT = HRESULT(UIA_E_ELEMENTNOTAVAILABLE.cast_signed());
const TIMED_OUT: HRESULT = HRESULT(UIA_E_TIMEOUT.cast_signed());

/// The interface as last published. Nothing in it changes.
#[derive(Debug)]
pub(super) struct Snapshot {
    pub(super) tree: Tree,
    /// Physical pixels per DIP when it was published.
    pub(super) scale: f64,
}

/// Neither lock is ever held during a call that waits for UI Automation or for the window: a
/// client's thread that waits for one waits for a copy, never for the window's thread.
#[derive(Debug)]
pub(super) struct Shared {
    /// The window; 0 once it is closing.
    hwnd: AtomicIsize,
    snapshot: Mutex<Arc<Snapshot>>,
    requests: Mutex<Vec<AccessRequest>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    pub(super) fn new(hwnd: HWND) -> Shared {
        Shared {
            hwnd: AtomicIsize::new(hwnd.0 as isize),
            snapshot: Mutex::new(Arc::new(Snapshot {
                tree: Tree::default(),
                scale: 1.0,
            })),
            requests: Mutex::default(),
        }
    }

    /// The window, while it is there.
    pub(super) fn window(&self) -> Result<HWND> {
        match self.hwnd.load(Ordering::SeqCst) {
            0 => Err(NOT_AVAILABLE.into()),
            hwnd => Ok(HWND(hwnd as *mut c_void)),
        }
    }

    pub(super) fn snapshot(&self) -> Arc<Snapshot> {
        Arc::clone(&lock(&self.snapshot))
    }

    /// Publishes `nodes`: what there is now, or `None` if nothing changed.
    pub(super) fn publish(&self, nodes: Vec<AccessNode>, scale: f64) -> Option<Arc<Snapshot>> {
        let old = self.snapshot();
        let tree = Tree::new(nodes);
        #[allow(clippy::float_cmp)] // the same DPI gives the same number
        if old.tree == tree && old.scale == scale {
            return None;
        }
        let new = Arc::new(Snapshot { tree, scale });
        *lock(&self.snapshot) = Arc::clone(&new);
        Some(new)
    }

    /// Hands `request` to the window's thread, which gets it after this call returned.
    pub(super) fn request(&self, request: AccessRequest) -> Result<()> {
        let hwnd = self.window()?;
        let mut waiting = lock(&self.requests);
        if waiting.len() >= MAX_REQUESTS {
            return Err(TIMED_OUT.into());
        }
        // SAFETY: PostMessageW takes any handle value; a stale one only makes it fail. The
        // message carries nothing. It does not wait for the window, so the lock may be held: a
        // request that could not be told is not left behind.
        unsafe { PostMessageW(Some(hwnd), WM_ACCESS, WPARAM(0), LPARAM(0)) }?;
        waiting.push(request);
        Ok(())
    }

    pub(super) fn take_requests(&self) -> Vec<AccessRequest> {
        std::mem::take(&mut *lock(&self.requests))
    }

    /// The window is closing: from now on every provider answers that its element is gone.
    pub(super) fn close(&self) {
        self.hwnd.store(0, Ordering::SeqCst);
        lock(&self.requests).clear();
        let empty = Arc::new(Snapshot {
            tree: Tree::default(),
            scale: 1.0,
        });
        *lock(&self.snapshot) = empty;
    }
}
