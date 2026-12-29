//! A UI Automation client for one window: what a screen reader does, without one. It walks the
//! tree of the window, asks its elements to do things and listens to what changes.
//!
//! It only ever looks at the window it was given, after checking whose it is, and drops the
//! events of any other process before reading more than their process id.

use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use dolf_platform::PlatformError;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoIncrementMTAUsage};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationElement, IUIAutomationExpandCollapsePattern,
    IUIAutomationInvokePattern, IUIAutomationSelectionItemPattern, IUIAutomationValuePattern,
    UIA_ExpandCollapsePatternId, UIA_InvokePatternId, UIA_SelectionItemPatternId,
    UIA_ValuePatternId,
};
use windows::core::{BSTR, Interface, Result};

mod element;
mod listen;
mod text;

pub use element::AccessElement;
pub use listen::{AccessChange, AccessListener};
pub use text::{TextBy, TextCursor, TextFound};

use super::post::ensure_owned;

/// Most milliseconds a call to the window may take before it fails: a window that hangs fails a
/// test instead of stopping it.
const TIMEOUT_MS: u32 = 10_000;

/// COM for the clients of this process: multithreaded, in threads without windows, as the
/// documentation asks of a client. It is never let go: tests run in parallel, and none should end
/// it for the others.
fn start_com() -> Result<()> {
    static STARTED: OnceLock<Result<()>> = OnceLock::new();
    let started = STARTED.get_or_init(|| {
        // SAFETY: no arguments; the usage it counts is kept until the process ends.
        unsafe { CoIncrementMTAUsage() }.map(|_| ())
    });
    started.clone()
}

/// One client at a time. A screen reader is one in its process, and the library is not at ease
/// with more: when two threads start one at once, some calls fail (`E_FAIL`) before they reach
/// any window or never return, and with several listening one hears nothing now and then.
static ALONE: Mutex<()> = Mutex::new(());

fn failed(call: &'static str) -> impl Fn(windows::core::Error) -> PlatformError {
    move |err| PlatformError::Win32 {
        call,
        code: err.code().0.cast_unsigned(),
    }
}

/// A client connected to a window. Another one in this process waits until it is dropped, so a
/// thread must not ask for two.
#[derive(Debug)]
pub struct AccessClient {
    automation: IUIAutomation2,
    root: IUIAutomationElement,
    owner_pid: u32,
    /// The last field: the next client starts when the interfaces above are released.
    _alone: MutexGuard<'static, ()>,
}

impl AccessClient {
    /// Asks the window for its tree, as a screen reader does when it finds it.
    ///
    /// # Errors
    /// [`PlatformError::WindowNotOwned`] if `hwnd` is not a window of `owner_pid`;
    /// [`PlatformError::Win32`] if UI Automation fails.
    pub fn connect(
        hwnd: isize,
        owner_pid: u32,
    ) -> std::result::Result<AccessClient, PlatformError> {
        let hwnd = HWND(ensure_owned(hwnd, owner_pid)?);
        start_com().map_err(failed("CoIncrementMTAUsage"))?;
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: COM is up on this thread; the class implements the interface.
        let automation: IUIAutomation2 =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }
                .map_err(failed("CUIAutomation8"))?;
        // SAFETY: plain settings of a live object, and a window that was checked above.
        let root = unsafe {
            automation
                .SetConnectionTimeout(TIMEOUT_MS)
                .and_then(|()| automation.SetTransactionTimeout(TIMEOUT_MS))
                // By default every request brings the window to the front first.
                .and_then(|()| automation.SetAutoSetFocus(false))
                .and_then(|()| automation.ElementFromHandle(hwnd))
        }
        .map_err(failed("ElementFromHandle"))?;
        Ok(AccessClient {
            automation,
            root,
            owner_pid,
            _alone: alone,
        })
    }

    /// The window and everything in it, parents before their children.
    ///
    /// # Errors
    /// [`PlatformError::Win32`] if the window is gone or does not answer.
    pub fn tree(&self) -> std::result::Result<Vec<AccessElement>, PlatformError> {
        element::read(&self.automation, &self.root).map_err(failed("BuildUpdatedCache"))
    }

    /// Listens to what changes in the window until the listener is dropped.
    ///
    /// # Errors
    /// [`PlatformError::Win32`] if UI Automation refuses a handler.
    pub fn listen(&self) -> std::result::Result<AccessListener, PlatformError> {
        AccessListener::new(&self.automation, &self.root, self.owner_pid)
            .map_err(failed("AddEventHandler"))
    }

    /// Presses the element.
    ///
    /// # Errors
    /// [`PlatformError::Win32`] if it cannot be pressed, is disabled or is gone.
    pub fn press(&self, on: &AccessElement) -> std::result::Result<(), PlatformError> {
        // SAFETY: a live element and the interface of the pattern it is asked for.
        unsafe {
            on.element
                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                .and_then(|p| p.Invoke())
        }
        .map_err(failed("Invoke"))
    }

    /// Makes the element the selected one of its kind.
    ///
    /// # Errors
    /// [`PlatformError::Win32`] if it is not a choice, is disabled or is gone.
    pub fn select(&self, on: &AccessElement) -> std::result::Result<(), PlatformError> {
        // SAFETY: as in `press`.
        unsafe {
            on.element
                .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )
                .and_then(|p| p.Select())
        }
        .map_err(failed("Select"))
    }

    /// Opens the menu of the element, or closes it.
    ///
    /// # Errors
    /// [`PlatformError::Win32`] if it opens nothing, is disabled or is gone.
    pub fn expand(&self, on: &AccessElement, open: bool) -> std::result::Result<(), PlatformError> {
        // SAFETY: as in `press`.
        unsafe {
            on.element
                .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                    UIA_ExpandCollapsePatternId,
                )
                .and_then(|p| if open { p.Expand() } else { p.Collapse() })
        }
        .map_err(failed("Expand"))
    }

    /// Gives the element the keyboard focus.
    ///
    /// # Errors
    /// [`PlatformError::Win32`] if it cannot have it, is disabled or is gone.
    pub fn focus(&self, on: &AccessElement) -> std::result::Result<(), PlatformError> {
        // SAFETY: a live element.
        unsafe { on.element.SetFocus() }.map_err(failed("SetFocus"))
    }

    /// Writes `text` in the element.
    ///
    /// # Errors
    /// [`PlatformError::Win32`] if it is not a field, is read-only or is gone.
    pub fn set_value(
        &self,
        on: &AccessElement,
        text: &str,
    ) -> std::result::Result<(), PlatformError> {
        // SAFETY: as in `press`; the text outlives the call.
        unsafe {
            on.element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .and_then(|p| p.SetValue(&BSTR::from(text)))
        }
        .map_err(failed("SetValue"))
    }

    /// The name of the element as it is now, not as it was read.
    ///
    /// # Errors
    /// [`PlatformError::Win32`] if it is gone.
    pub fn name_now(&self, of: &AccessElement) -> std::result::Result<String, PlatformError> {
        // SAFETY: a live interface, whatever became of the element.
        let name = unsafe { of.element.CurrentName() };
        name.map(|n| n.to_string()).map_err(failed("CurrentName"))
    }

    /// The tag of the element at `(x, y)` in screen pixels, if it is of this window's process.
    #[must_use]
    pub fn tag_at(&self, x: i32, y: i32) -> Option<String> {
        element::tag_at(&self.automation.cast().ok()?, (x, y), self.owner_pid)
    }
}
