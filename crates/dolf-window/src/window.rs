//! The Win32 window and its window procedure.
//!
//! The window procedure translates messages into [`WindowEvent`]s and queues them in the
//! window's [`State`]; [`crate::run`] delivers them between messages. A window call made by the
//! app that sends messages back (`SetWindowPos`, `DestroyWindow`) therefore only queues events.
//!
//! The one exception is the modal size/move and menu loops, which run inside
//! `DispatchMessageW` and starve `run`. Between `WM_ENTERSIZEMOVE`/`WM_ENTERMENULOOP` and the
//! matching exit message, the window procedure drives the app synchronously from `WM_SIZE`,
//! `WM_WAKE`, `WM_PAINT` and a timer that exists only during that interval. It reaches the app
//! through the type-erased [`Driver`] that `run` registers. The `delivering` flag guarantees at
//! most one `&mut` to the driver at a time: whoever sets it (run, or the window procedure) is
//! the only one that dereferences the driver until it clears it, and a nested attempt only
//! queues. Only `WM_SIZE` waits for the swap chain to take a frame; the others leave the frame
//! for the next tick, because the thread that would wait is the one that moves the window.
//!
//! A panic in the app during such a tick cannot unwind through the window procedure (an
//! `extern "system"` function aborts instead). The tick catches it, stores the payload in the
//! [`State`] and stops ticking; `run` resumes the unwind as soon as the call that dispatched
//! the message returns, so the app's `catch_unwind` sees an ordinary panic out of `run`.
//!
//! Security (S5): messages the window does not know, `WM_COPYDATA` included, go to
//! `DefWindowProcW`. The message filter is never widened and files are never accepted.
//!
//! # Spoofable messages
//!
//! Any process of the same user and integrity level can post or send any message to the
//! window (UIPI only blocks lower integrity levels). The window procedure therefore never lets
//! the identity of a message decide memory safety; a spoofed message can at worst cause a
//! same-user denial of service. The messages whose meaning is trusted, and what each relies on:
//!
//! - `WM_NCCREATE`: adopts a state only if `GWLP_USERDATA` is still 0, the message does not
//!   come from another thread (`InSendMessage`) and `Window::create` on this thread is inside
//!   `CreateWindowExW` (the thread-local creating pointer). The pointer comes from that
//!   thread-local, never from `lParam`. A spoof is answered with 0 without reading `lParam`.
//! - `WM_DESTROY`: carries no meaning here (not even "being destroyed"); a spoof does nothing.
//! - `WM_NCDESTROY`: detaches the state from the window and marks it destroyed. A spoof ends
//!   `run` and detaches the waker (denial of service); dropping the `Window` still destroys the
//!   window (asking `IsWindow`, not the flag) and only then frees the state, which nothing
//!   references any more.
//! - `WM_DPICHANGED`: the `RECT` is read only from a synchronous send (the system refuses to
//!   post it). A spoof can resize the window and change the DPI the app renders at.
//! - `WM_ENTERSIZEMOVE`/`WM_EXITSIZEMOVE`, `WM_ENTERMENULOOP`/`WM_EXITMENULOOP`: only change
//!   the (saturating) modal depth and the pacing timer, and tell the app that a move
//!   ended, when it releases the drivers of the other displays. A spoof makes the app tick from the
//!   window procedure (still under the delivery guard) or keeps a 16 ms timer alive.
//! - `WM_MOVE`: during a move, asks where the window is (nothing is read from the message). A
//!   spoof makes the app load the drivers of the other displays, once per run.
//! - The registered marker (`"DolfTerm.MetricsMark"`): becomes an event, which the app ignores
//!   unless metrics were requested on the command line (S3).
//! - The registered test command (`"DolfTerm.TestCommand"`): registered and turned into an
//!   event only in debug builds whose window asked for it (`WindowOptions::test_commands`);
//!   otherwise it is an unknown message and goes to `DefWindowProcW`.
//! - `WM_APP` wake: queues a `Wake` event; a spoof costs one extra delivery.
//! - `WM_GETOBJECT` with `UiaRootObjectId` (S31): any program can ask for the UI Automation
//!   provider, as screen readers do, and sees what the window shows (never a terminal's text).
//!   From the first one on the app describes its interface when it changes; a spoof costs that
//!   work. Its answer is a key only UI Automation can use. Any other object goes to
//!   `DefWindowProcW`.
//! - `WM_APP + 1` (access): delivers the requests the providers queued. It carries nothing, so a
//!   spoof delivers what was going to arrive, normally nothing.
//! - Mouse messages (S11): `WM_LBUTTONDOWN`/`UP`, `WM_MBUTTONDOWN`/`UP`, `WM_RBUTTONDOWN`/`UP`,
//!   `WM_MOUSEMOVE` and `WM_MOUSEWHEEL` become events whose coordinates and modifiers are
//!   whatever the sender chose (any signed 16-bit point). A spoofed right-click would paste.
//!   The app copies or pastes on a right-click only while it has the focus; a real click on an
//!   inactive window activates it first, so this refuses clicks posted to a background window
//!   (a sender that also spoofs `WM_SETFOCUS` gets past it). S8 then mitigates it only without
//!   bracketed paste, where a paste with a line break asks for confirmation and one without a
//!   line break is never executed by itself. With bracketed paste on, a spoofed right-click
//!   pastes multi-line text without asking, as bracketed data with ESC stripped, so it cannot
//!   close the bracket early. UIPI still blocks lower integrity levels. A spoofed press also
//!   takes the mouse capture until the matching release, the next capture or focus loss
//!   (denial of service). A spoofed left click on the app's chrome would open, close or
//!   activate a tab or fold the sidebar; the app acts on chrome clicks only while it has the
//!   focus (S20), which refuses them on a background window in the same way.
//!   Double-click messages are never produced (the class has no `CS_DBLCLKS`), so spoofed ones
//!   go to `DefWindowProcW`.
//! - `WM_CAPTURECHANGED`, `WM_KILLFOCUS`: with buttons held, cancel the press (`MouseCancel`)
//!   and release the capture (the app then reports the release of every button the
//!   application saw pressed); a spoof only interrupts a drag.
//! - `WM_MOUSELEAVE`: queues `MouseLeave`, which only clears what the app highlights under the
//!   pointer; a spoof clears a hover until the next move.
//! - `WM_TIMER` with the drag timer's id: repeats the last pointer move, and only while that
//!   timer runs and a button is held; otherwise it is ignored.
//! - `WM_SETCURSOR`: sets the I-beam, or a resize cursor over pane separators (client area).
//! - Key messages: `WM_KEYDOWN`/`WM_SYSKEYDOWN` and `WM_KEYUP`/`WM_SYSKEYUP` become `Key` and
//!   `KeyUp` events whose code, scan code and lParam flags are whatever the sender chose (the
//!   modifiers and `control` come from this thread's key state). A spoof types like a spoofed
//!   `WM_CHAR` does; UIPI still blocks lower integrity levels.
//! - IME messages (S13): `WM_IME_STARTCOMPOSITION` is consumed and does nothing.
//!   `WM_IME_COMPOSITION` uses its lParam only as flags (`GCS_COMPSTR`, `GCS_RESULTSTR`) and
//!   reads the strings from this window's own input context (`ImmGetContext` of this window),
//!   never from the message, with every read bounded. A spoofed one can only re-deliver what
//!   the window's IME already holds (normally nothing: an empty commit is dropped) or clear
//!   the provisional text, and since `DefWindowProcW` never sees it, no `WM_IME_CHAR`/`WM_CHAR`
//!   follows. `WM_IME_ENDCOMPOSITION` only queues `ImeEnd`, which clears the provisional text.
//!
//! Only with `custom_frame` (S16, see [`crate::chrome`]):
//!
//! - `WM_NCCALCSIZE`, `WM_GETMINMAXINFO`: the pointer in lParam is read and written only for a
//!   synchronous send (the system refuses to post either, see the test
//!   `posted_pointer_messages_are_refused`, and marshals a cross-process send), and never when
//!   null. A spoof from this process could only pass a bad pointer through code that already
//!   has the window. Maximized, `WM_NCCALCSIZE` also asks the shell which monitor edges hold
//!   an auto-hide taskbar (`SHAppBarMessage`); a spoof only repeats those queries.
//! - `WM_NCHITTEST`: answers with the app's regions inside the client area and, outside it,
//!   with `DefWindowProcW`'s answer only if it is a resize edge (anything else becomes
//!   `HTNOWHERE`). It changes no state.
//! - `WM_NCMOUSEMOVE`, `WM_NCMOUSELEAVE`: only queue `CaptionHover` when the hovered button
//!   changes (a spoof changes what the app highlights).
//! - `WM_NCLBUTTONDOWN`/`WM_NCLBUTTONDBLCLK`/`WM_NCLBUTTONUP` with a caption button's code
//!   (wParam): a release acts only on the button whose press this window recorded and has
//!   not cleared since (released, another press, the pointer leaving the non-client area,
//!   focus or capture loss), so a forged release alone does nothing. A forged press and
//!   release minimize, maximize or restore, or queue `CloseRequested`, as a forged
//!   `WM_SYSCOMMAND` or `WM_CLOSE` would.
//! - `WM_SIZE`: `Maximized` follows `IsZoomed`, never the message's wParam, so a forged
//!   `WM_SIZE(SIZE_MAXIMIZED)` reports no maximize; a spoof can only queue a `Resized` or
//!   `Minimized` with the sender's values, as without the custom frame.
//! - `WM_DPICHANGED` also sets the DPI the frame thickness and the minimum size are computed
//!   at; a spoof can thicken or thin the frame until the next real DPI change.
//!
//! The S5 bans stand: no `ChangeWindowMessageFilterEx` (the filter is never widened) and no
//! `DragAcceptFiles` (files are never accepted).

mod class;
mod frame;
mod geometry;
mod icon;
mod keyboard;
mod options;
mod pointer;
mod procedure;
mod state;

use crate::chrome::{CaptionButton, ChromeRegions};
use crate::waker::WakeShared;
use crate::{AccessNode, Waker};
use class::{CLASS_NAME, globals, test_command_message};
use geometry::{MAX_CLIENT_DIP, outer_size, set_dwm_attributes, window_dpi};
use icon::set_icons;

pub use options::{Show, WindowError, WindowOptions};
pub use pointer::wheel_scroll_lines;
pub(crate) use state::{Driver, State};
use std::cell::Cell;
use std::ffi::c_void;
use std::fmt;
use std::ptr::{self, NonNull};
use std::sync::Arc;
use windows::Win32::Foundation::{HINSTANCE, HWND, RECT};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DestroyWindow, GWLP_USERDATA, GetClientRect, GetWindowLongPtrW,
    IsWindow, IsZoomed, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
};
use windows::core::PCWSTR;

const STYLE: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE = WS_OVERLAPPEDWINDOW;
const EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0);

thread_local! {
    /// The state that `Window::create` on this thread hands to the window it is creating; set
    /// only for the duration of `CreateWindowExW` and taken by that window's `WM_NCCREATE`.
    static CREATING: Cell<*const State> = const { Cell::new(ptr::null()) };
}

/// A top-level Win32 window. Not `Send`: a window belongs to the thread that created it, and
/// [`crate::run`] must run on that thread.
pub struct Window {
    hwnd: HWND,
    state: NonNull<State>,
    wake: Arc<WakeShared>,
}

impl fmt::Debug for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Window")
            .field("hwnd", &self.hwnd.0)
            .finish_non_exhaustive()
    }
}

impl Window {
    /// Creates the window (shown as `opts.show` says), with a dark title bar and a black
    /// background, sized so its client area is `opts.client_dip` at the monitor's DPI.
    ///
    /// # Errors
    /// `InvalidOptions` for a zero or oversized client area or a title with NUL; `Win32` when
    /// class registration or window creation fails.
    pub fn create(opts: &WindowOptions) -> Result<Window, WindowError> {
        let (w, h) = opts.client_dip;
        if !(1..=MAX_CLIENT_DIP).contains(&w) || !(1..=MAX_CLIENT_DIP).contains(&h) {
            return Err(WindowError::InvalidOptions("client size out of range"));
        }
        if opts.title.contains('\0') {
            return Err(WindowError::InvalidOptions("title contains NUL"));
        }
        if opts.icon_resource == Some(0) {
            return Err(WindowError::InvalidOptions("icon resource id 0"));
        }
        let globals = globals()?;
        let test_command = test_command_message(opts.test_commands)?;
        let title: Vec<u16> = opts.title.encode_utf16().chain(Some(0)).collect();
        let wake = Arc::new(WakeShared::default());
        let state = NonNull::from(Box::leak(Box::new(State::new(
            opts,
            globals,
            test_command,
            Arc::clone(&wake),
        ))));

        // SAFETY: plain query.
        let system_dpi = unsafe { GetDpiForSystem() };
        let frame = opts.custom_frame;
        let created = outer_size(opts.client_dip, system_dpi, frame).and_then(|(ow, oh)| {
            // The window procedure adopts the state from CREATING in WM_NCCREATE, never from the
            // create parameter (see "Spoofable messages").
            CREATING.with(|c| c.set(state.as_ptr().cast_const()));
            // SAFETY: the class is registered and `title` is NUL-terminated and outlives the call.
            let created = unsafe {
                CreateWindowExW(
                    EX_STYLE,
                    CLASS_NAME,
                    PCWSTR(title.as_ptr()),
                    STYLE,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    ow,
                    oh,
                    None,
                    None,
                    Some(HINSTANCE(globals.hinstance as *mut c_void)),
                    None,
                )
            };
            // Still set if creation failed before WM_NCCREATE.
            CREATING.with(|c| c.set(ptr::null()));
            created.map_err(|e| WindowError::win32("CreateWindowExW", &e))
        });
        let hwnd = match created {
            Ok(hwnd) => hwnd,
            Err(e) => {
                // SAFETY: no window references the state (creation failed, and WM_NCDESTROY
                // cleared GWLP_USERDATA if WM_NCCREATE had run), so this is the only owner.
                drop(unsafe { Box::from_raw(state.as_ptr()) });
                return Err(e);
            }
        };
        // From here on, Drop destroys the window and frees the state.
        let window = Window { hwnd, state, wake };
        window.wake.attach(hwnd.0 as isize);

        set_dwm_attributes(hwnd, opts.custom_frame)?;

        // The window may have opened on a monitor whose DPI differs from the system DPI.
        let dpi = window.dpi();
        if let Some(id) = opts.icon_resource {
            set_icons(window.state(), hwnd, id, dpi);
        }
        if dpi != system_dpi {
            let (ow, oh) = outer_size(opts.client_dip, dpi, frame)?;
            // SAFETY: a window owned by this thread; no pointers.
            unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    ow,
                    oh,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                )
            }
            .map_err(|e| WindowError::win32("SetWindowPos", &e))?;
        }
        // Messages sent during creation are not app events; the app queries the initial size.
        window.state().events.borrow_mut().clear();
        if let Some(show) = opts.show.command() {
            // SAFETY: a window owned by this thread. The return value is the previous
            // visibility, not an error.
            let _ = unsafe { ShowWindow(hwnd, show) };
        }
        Ok(window)
    }

    /// The raw `HWND`.
    #[must_use]
    pub fn hwnd(&self) -> isize {
        self.hwnd.0 as isize
    }

    /// The window's current DPI (96 = 100 %).
    #[must_use]
    pub fn dpi(&self) -> u32 {
        window_dpi(self.hwnd)
    }

    /// Sets the title-bar regions `WM_NCHITTEST` and `WM_SETCURSOR` answer with, in physical
    /// client pixels; the app calls it on every layout. Only used with `custom_frame`.
    pub fn set_chrome_regions(&self, regions: ChromeRegions) {
        *self.state().regions.borrow_mut() = regions;
    }

    /// Whether the window is maximized.
    #[must_use]
    pub fn is_maximized(&self) -> bool {
        // SAFETY: plain query; an invalid handle returns FALSE.
        unsafe { IsZoomed(self.hwnd) }.as_bool()
    }

    /// The client-area size in physical pixels (`(0, 0)` once the window is destroyed).
    #[must_use]
    pub fn client_size_px(&self) -> (u32, u32) {
        let mut rect = RECT::default();
        // SAFETY: valid out pointer; an invalid handle only makes the call fail.
        if unsafe { GetClientRect(self.hwnd, &raw mut rect) }.is_err() {
            return (0, 0);
        }
        let w = u32::try_from(rect.right - rect.left).unwrap_or(0);
        let h = u32::try_from(rect.bottom - rect.top).unwrap_or(0);
        (w, h)
    }

    /// Sets the title bar text. A NUL ends the title (window text cannot contain one); a failure
    /// keeps the previous title.
    pub fn set_title(&self, title: &str) {
        let wide = wide_until_nul(title);
        // SAFETY: a window owned by this thread; `wide` is NUL-terminated and outlives the call.
        // WM_SETTEXT goes to DefWindowProcW and queues no app event.
        let _ = unsafe { SetWindowTextW(self.hwnd, PCWSTR(wide.as_ptr())) };
    }

    /// Places the IME composition at (`x`, `y`), the top-left corner of the cursor cell, and
    /// keeps the candidate list off the line of height `line_height` that starts there. All in
    /// physical client pixels. Does nothing when the window has no input context (no IME) or is
    /// gone.
    pub fn set_ime_area(&self, x: i32, y: i32, line_height: i32) {
        crate::ime::set_area(self.hwnd, x, y, line_height);
    }

    /// Drops what the IME is composing, for when what it was being written in loses the keys:
    /// confirmed later, the text would go elsewhere. The caller forgets the provisional text it
    /// has: this queues no `ImeComposition`, `ImeCommit` nor `ImeEnd`.
    pub fn cancel_composition(&self) {
        let cancelling = &self.state().ime_cancelling;
        cancelling.set(true);
        crate::ime::cancel(self.hwnd);
        cancelling.set(false);
    }

    /// Whether a UI Automation client asked for the interface
    /// ([`WindowEvent::AccessStarted`](crate::WindowEvent::AccessStarted)): until then there is
    /// nobody to describe it to.
    #[must_use]
    pub fn access_active(&self) -> bool {
        self.state().access.active()
    }

    /// Shows the UI Automation clients the interface as `nodes` describe it, and tells the ones
    /// that listen what changed. Does nothing without a client, or if nothing changed.
    pub fn publish_access(&self, nodes: Vec<AccessNode>) {
        self.state().access.publish(nodes, self.dpi());
    }

    /// Does what a click on the caption button does, for the requests of UI Automation clients
    /// (the app checks S20 first).
    pub fn click_caption(&self, button: CaptionButton) {
        frame::click_caption(self.state(), self.hwnd, button);
    }

    /// A handle that wakes this window's run loop from any thread.
    #[must_use]
    pub fn waker(&self) -> Waker {
        Waker::new(Arc::clone(&self.wake))
    }

    /// Destroys the window (idempotent). A running [`crate::run`] returns afterwards.
    ///
    /// Asks `IsWindow` rather than the `destroyed` flag, which a spoofed `WM_NCDESTROY` can set
    /// on a live window.
    pub fn close(&self) {
        // SAFETY: plain query on our own handle.
        if unsafe { IsWindow(Some(self.hwnd)) }.as_bool() {
            // Here and not in WM_DESTROY, which another process can fake.
            self.state().access.close(self.hwnd);
            // SAFETY: the window belongs to this thread (`Window` is not `Send`). A failure
            // leaves nothing to clean up here; Drop re-checks.
            let _ = unsafe { DestroyWindow(self.hwnd) };
        }
    }

    pub(crate) fn state(&self) -> &State {
        // SAFETY: the state is allocated in `create` and freed only in Drop.
        unsafe { self.state.as_ref() }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.close();
        let ours = self.state.as_ptr() as isize;
        // SAFETY: plain query on our own handle.
        let alive = unsafe { IsWindow(Some(self.hwnd)) }.as_bool();
        // SAFETY: plain query on our own handle.
        if alive && unsafe { GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) } == ours {
            // DestroyWindow failed: detach the state so the window procedure cannot reach it.
            // SAFETY: a window of this thread; storing 0 makes the procedure fall through to
            // DefWindowProcW.
            unsafe { SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0) };
        }
        self.wake.detach();
        // SAFETY: allocated in `create` with Box; the window procedure no longer references it
        // (the window is gone, or WM_NCDESTROY or the line above cleared GWLP_USERDATA, and
        // WM_NCCREATE never adopts it again) and this is the only owner.
        drop(unsafe { Box::from_raw(self.state.as_ptr()) });
    }
}

/// UTF-16 of `text` up to its first NUL, NUL-terminated.
pub(crate) fn wide_until_nul(text: &str) -> Vec<u16> {
    text.encode_utf16()
        .take_while(|&u| u != 0)
        .chain(Some(0))
        .collect()
}
