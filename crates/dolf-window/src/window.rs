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
//! queues.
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
//!   the (saturating) modal depth and the pacing timer. A spoof makes the app tick from the
//!   window procedure (still under the delivery guard) or keeps a 16 ms timer alive.
//! - The registered marker (`"DolfTerm.MetricsMark"`): becomes an event, which the app ignores
//!   unless metrics were requested on the command line (S3).
//! - `WM_APP` wake: queues a `Wake` event; a spoof costs one extra delivery.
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
//!   (denial of service).
//!   Double-click messages are never produced (the class has no `CS_DBLCLKS`), so spoofed ones
//!   go to `DefWindowProcW`.
//! - `WM_CAPTURECHANGED`, `WM_KILLFOCUS`: with buttons held, cancel the press (`MouseCancel`)
//!   and release the capture (the app then reports the release of every button the
//!   application saw pressed); a spoof only interrupts a drag.
//! - `WM_TIMER` with the drag timer's id: repeats the last pointer move, and only while that
//!   timer runs and a button is held; otherwise it is ignored.
//! - `WM_SETCURSOR`: only sets the I-beam cursor (over the client area).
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
//! The S5 bans stand: no `ChangeWindowMessageFilterEx` (the filter is never widened) and no
//! `DragAcceptFiles` (files are never accepted).

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::fmt;
use std::ptr::{self, NonNull};
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{
    GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, GetStockObject, HBRUSH, ScreenToClient, ValidateRect,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
    GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, GetCapture, GetDoubleClickTime, GetKeyState, GetKeyboardLayout,
    GetKeyboardState, ReleaseCapture, SetCapture, ToUnicodeEx, VIRTUAL_KEY, VK_CAPITAL, VK_CONTROL,
    VK_F4, VK_LCONTROL, VK_LMENU, VK_MENU, VK_NUMLOCK, VK_RCONTROL, VK_RMENU, VK_SCROLL, VK_SHIFT,
    VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect,
    GetMenuState, GetMessageTime, GetSystemMenu, GetSystemMetrics, GetWindowLongPtrW, HCURSOR,
    HTCLIENT, IDC_ARROW, IDC_IBEAM, InSendMessage, IsWindow, KillTimer, LoadCursorW, MF_BYCOMMAND,
    MF_DISABLED, MF_GRAYED, RegisterClassExW, RegisterWindowMessageW, SC_CLOSE, SIZE_MINIMIZED,
    SM_CXDOUBLECLK, SM_CYDOUBLECLK, SPI_GETWHEELSCROLLLINES, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetCursor, SetTimer,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, SystemParametersInfoW,
    WINDOW_EX_STYLE, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DPICHANGED, WM_ENTERMENULOOP,
    WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITMENULOOP, WM_EXITSIZEMOVE, WM_IME_COMPOSITION,
    WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS,
    WM_SIZE, WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASS_STYLES,
    WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCWSTR, w};

use crate::events::{ControlKeys, EventQueue, KeyLparam, Utf16Decoder, low_word};
use crate::mouse::{ClickCounter, ClickRules, DRAG_TIMER_MS, DragTimer, TimerChange, WheelLines};
use crate::waker::{WM_WAKE, WakeShared};
use crate::{KeyInput, KeyMods, MouseButton, MouseButtons, Waker, WindowEvent};

const CLASS_NAME: PCWSTR = w!("DolfTerm.Window");
const STYLE: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE = WS_OVERLAPPEDWINDOW;
const EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0);
/// Largest accepted client size per axis, in DIP.
const MAX_CLIENT_DIP: u32 = 16_384;
/// `ToUnicodeEx` flag: do not change the keyboard state (dead keys); Windows 10 1607+.
const TO_UNICODE_KEEP_STATE: u32 = 1 << 2;
/// Timer that paces the app while a modal size/move or menu loop runs (and only then).
const MODAL_TIMER_ID: usize = 1;
const MODAL_TIMER_MS: u32 = 16;
/// Timer that repeats the last pointer move while a drag holds the pointer outside the client
/// area (and only then).
const DRAG_TIMER_ID: usize = 2;
/// `MK_*` flags in the low word of a mouse message's wParam (winuser.h).
const MK_SHIFT: u16 = 0x0004;
const MK_CONTROL: u16 = 0x0008;

/// Errors of window creation and of the run loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WindowError {
    /// A Win32 call failed with this HRESULT.
    #[error("{call} failed: 0x{code:08x}")]
    Win32 { call: &'static str, code: u32 },
    /// The options cannot describe a window.
    #[error("invalid window options: {0}")]
    InvalidOptions(&'static str),
}

impl WindowError {
    pub(crate) fn win32(call: &'static str, error: &windows::core::Error) -> Self {
        // Reinterpret the HRESULT bits for display.
        #[allow(clippy::cast_sign_loss)]
        let code = error.code().0 as u32;
        Self::Win32 { call, code }
    }

    pub(crate) fn last_error(call: &'static str) -> Self {
        // SAFETY: reads the calling thread's last-error value.
        let code = unsafe { GetLastError() };
        Self::win32(call, &windows::core::Error::from(code.to_hresult()))
    }
}

/// How to create a [`Window`].
#[derive(Debug, Clone)]
pub struct WindowOptions {
    pub title: String,
    /// Client-area size in DIP; scaled by the DPI of the monitor the window opens on.
    pub client_dip: (u32, u32),
    pub visible: bool,
}

/// Process-wide registration, done once.
struct Globals {
    hinstance: isize,
    marker: u32,
    /// The shared system I-beam cursor (`HCURSOR` bits; never freed).
    ibeam: isize,
}

fn globals() -> Result<&'static Globals, WindowError> {
    static GLOBALS: OnceLock<Result<Globals, WindowError>> = OnceLock::new();
    GLOBALS.get_or_init(register).as_ref().map_err(|e| *e)
}

fn register() -> Result<Globals, WindowError> {
    // Fails with ERROR_ACCESS_DENIED when the awareness is already set (by an earlier call or
    // the manifest); either way the process ends up per-monitor aware, so the result is ignored.
    // SAFETY: no pointers; only sets a process-wide default.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    // SAFETY: a null module name returns the handle of the executable; nothing is freed.
    let module = unsafe { GetModuleHandleW(None) }
        .map_err(|e| WindowError::win32("GetModuleHandleW", &e))?;
    let hinstance = HINSTANCE(module.0);
    // SAFETY: IDC_ARROW is a predefined system cursor; no instance is needed.
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }
        .map_err(|e| WindowError::win32("LoadCursorW", &e))?;
    // SAFETY: IDC_IBEAM is a predefined system cursor; no instance is needed.
    let ibeam = unsafe { LoadCursorW(None, IDC_IBEAM) }
        .map_err(|e| WindowError::win32("LoadCursorW", &e))?;
    let class = WNDCLASSEXW {
        cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(u32::MAX),
        // No CS_DBLCLKS: every press arrives as WM_*BUTTONDOWN and `ClickCounter` counts them.
        style: WNDCLASS_STYLES(0),
        lpfnWndProc: Some(wndproc),
        hInstance: hinstance,
        hCursor: cursor,
        // SAFETY: stock objects are owned by the system and never freed.
        hbrBackground: HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0),
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    // SAFETY: `class` is fully initialised and its strings are 'static.
    if unsafe { RegisterClassExW(&raw const class) } == 0 {
        return Err(WindowError::last_error("RegisterClassExW"));
    }
    // SAFETY: a NUL-terminated wide string literal.
    let marker = unsafe { RegisterWindowMessageW(w!("DolfTerm.MetricsMark")) };
    if marker == 0 {
        return Err(WindowError::last_error("RegisterWindowMessageW"));
    }
    Ok(Globals {
        hinstance: hinstance.0 as isize,
        marker,
        ibeam: ibeam.0 as isize,
    })
}

/// Per-window state, shared by the [`Window`] and its window procedure (through
/// `GWLP_USERDATA`). Only touched on the window's thread.
pub(crate) struct State {
    events: RefCell<EventQueue>,
    utf16: RefCell<Utf16Decoder>,
    destroyed: Cell<bool>,
    wake: Arc<WakeShared>,
    marker: u32,
    /// The app's driver while `run` is active (see the module docs).
    driver: Cell<Option<Driver>>,
    /// Someone holds the only `&mut` to the driver; nested delivery is refused (events queue).
    delivering: Cell<bool>,
    /// Nesting depth of modal size/move and menu loops.
    modal_depth: Cell<u32>,
    /// A panic caught in a modal tick, waiting for `run` to resume it.
    panic: RefCell<Option<Box<dyn Any + Send>>>,
    /// The I-beam cursor shown over the client area (`HCURSOR` bits).
    ibeam: isize,
    /// Buttons pressed in this window and not yet released or cancelled; the window holds the
    /// mouse capture while any is set.
    buttons: Cell<MouseButtons>,
    clicks: Cell<ClickCounter>,
    drag: Cell<DragTimer>,
    /// Client position and modifiers of the last mouse message (repeated by the drag timer).
    pointer: Cell<Pointer>,
    /// The last `MouseMove` queued; an identical one from `WM_MOUSEMOVE` is dropped.
    last_move: Cell<Option<MoveEvent>>,
}

/// The fields of a `MouseMove` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MoveEvent {
    x: i32,
    y: i32,
    mods: KeyMods,
    buttons: MouseButtons,
}

impl MoveEvent {
    fn event(self) -> WindowEvent {
        WindowEvent::MouseMove {
            x: self.x,
            y: self.y,
            mods: self.mods,
            buttons: self.buttons,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Pointer {
    x: i32,
    y: i32,
    mods: KeyMods,
}

thread_local! {
    /// The state that `Window::create` on this thread hands to the window it is creating; set
    /// only for the duration of `CreateWindowExW` and taken by that window's `WM_NCCREATE`.
    static CREATING: Cell<*const State> = const { Cell::new(ptr::null()) };
}

/// A type-erased pointer to `run`'s driver plus the monomorphised function that ticks it.
#[derive(Clone, Copy)]
pub(crate) struct Driver {
    pub(crate) data: NonNull<()>,
    /// Delivers queued events and draws a pending frame; `Err` carries a panic of the app,
    /// caught so that it does not unwind through the window procedure.
    ///
    /// # Safety
    /// `data` must be the live driver this function was instantiated for, and the caller must
    /// hold the `delivering` guard.
    pub(crate) tick: unsafe fn(NonNull<()>) -> std::thread::Result<()>,
}

impl State {
    fn push(&self, event: WindowEvent) {
        self.events.borrow_mut().push(event);
    }

    pub(crate) fn pop(&self) -> Option<WindowEvent> {
        self.events.borrow_mut().pop()
    }

    pub(crate) fn has_events(&self) -> bool {
        !self.events.borrow().is_empty()
    }

    pub(crate) fn destroyed(&self) -> bool {
        self.destroyed.get()
    }

    /// Registers `driver`, returning the previous registration (for nested `run`s).
    pub(crate) fn set_driver(&self, driver: Option<Driver>) -> Option<Driver> {
        self.driver.replace(driver)
    }

    /// Takes the delivery guard; `None` if someone already holds it.
    pub(crate) fn begin_delivery(&self) -> Option<DeliveryGuard<'_>> {
        if self.delivering.replace(true) {
            None
        } else {
            Some(DeliveryGuard { state: self })
        }
    }

    /// The panic caught in a modal tick, if any; `run` resumes it.
    pub(crate) fn take_panic(&self) -> Option<Box<dyn Any + Send>> {
        self.panic.borrow_mut().take()
    }

    /// Ticks the app from inside a modal loop, unless no loop is running, `run` is not active,
    /// the driver is already in use (then the events stay queued) or an earlier tick panicked
    /// (the app is not called again before `run` resumes that panic).
    fn drive_modal(&self) {
        if self.modal_depth.get() == 0 || self.destroyed() || self.panic.borrow().is_some() {
            return;
        }
        let Some(driver) = self.driver.get() else {
            return;
        };
        let Some(_guard) = self.begin_delivery() else {
            return;
        };
        // SAFETY: `run` registered `driver` and clears the registration before the driver goes
        // out of scope; `_guard` makes this the only live `&mut` to it.
        if let Err(payload) = unsafe { (driver.tick)(driver.data) } {
            *self.panic.borrow_mut() = Some(payload);
        }
    }
}

/// Holds `State::delivering`; released on drop (also on unwind).
pub(crate) struct DeliveryGuard<'a> {
    state: &'a State,
}

impl Drop for DeliveryGuard<'_> {
    fn drop(&mut self) {
        self.state.delivering.set(false);
    }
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
    /// Creates the window (hidden unless `opts.visible`), with a dark title bar and a black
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
        let globals = globals()?;
        let title: Vec<u16> = opts.title.encode_utf16().chain(Some(0)).collect();
        let wake = Arc::new(WakeShared::default());
        let state = NonNull::from(Box::leak(Box::new(State {
            events: RefCell::new(EventQueue::default()),
            utf16: RefCell::new(Utf16Decoder::default()),
            destroyed: Cell::new(false),
            wake: Arc::clone(&wake),
            marker: globals.marker,
            driver: Cell::new(None),
            delivering: Cell::new(false),
            modal_depth: Cell::new(0),
            panic: RefCell::new(None),
            ibeam: globals.ibeam,
            buttons: Cell::new(MouseButtons::default()),
            clicks: Cell::new(ClickCounter::default()),
            drag: Cell::new(DragTimer::default()),
            pointer: Cell::new(Pointer::default()),
            last_move: Cell::new(None),
        })));

        // SAFETY: plain query.
        let system_dpi = unsafe { GetDpiForSystem() };
        let created = outer_size(opts.client_dip, system_dpi).and_then(|(ow, oh)| {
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

        let dark = windows::core::BOOL(1);
        // SAFETY: the attribute is a BOOL and the pointer/size describe `dark`.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&dark).cast(),
                u32::try_from(size_of::<windows::core::BOOL>()).unwrap_or(4),
            )
        }
        .map_err(|e| WindowError::win32("DwmSetWindowAttribute", &e))?;

        // The window may have opened on a monitor whose DPI differs from the system DPI.
        let dpi = window.dpi();
        if dpi != system_dpi {
            let (ow, oh) = outer_size(opts.client_dip, dpi)?;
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
        if opts.visible {
            // SAFETY: a window owned by this thread. The return value is the previous
            // visibility, not an error.
            let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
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
        // SAFETY: plain query; returns 0 for an invalid handle.
        match unsafe { GetDpiForWindow(self.hwnd) } {
            0 => 96,
            dpi => dpi,
        }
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

/// Outer window size for a client area of `client_dip` at `dpi`.
fn outer_size(client_dip: (u32, u32), dpi: u32) -> Result<(i32, i32), WindowError> {
    let scale = |dip: u32| {
        let px = (u64::from(dip) * u64::from(dpi) + 48) / 96;
        i32::try_from(px).unwrap_or(i32::MAX)
    };
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: scale(client_dip.0),
        bottom: scale(client_dip.1),
    };
    // SAFETY: valid in/out pointer.
    unsafe { AdjustWindowRectExForDpi(&raw mut rect, STYLE, false, EX_STYLE, dpi) }
        .map_err(|e| WindowError::win32("AdjustWindowRectExForDpi", &e))?;
    Ok((rect.right - rect.left, rect.bottom - rect.top))
}

fn key_down(vk: u16) -> bool {
    // SAFETY: plain query of this thread's key state.
    let state = unsafe { GetKeyState(i32::from(vk)) };
    state < 0
}

/// This thread's key state (as `GetKeyState` sees it), all zero if it cannot be read.
fn keyboard_state() -> [u8; 256] {
    let mut keys = [0u8; 256];
    // SAFETY: a valid 256-byte output array.
    if unsafe { GetKeyboardState(&mut keys) }.is_err() {
        keys = [0; 256];
    }
    keys
}

fn pressed(keys: &[u8; 256], vk: VIRTUAL_KEY) -> bool {
    keys[usize::from(vk.0)] & 0x80 != 0
}

fn toggled(keys: &[u8; 256], vk: VIRTUAL_KEY) -> bool {
    keys[usize::from(vk.0)] & 0x01 != 0
}

/// Translates a key message. `sys` is `WM_SYSKEYDOWN`/`WM_SYSKEYUP` and `up` a release.
fn key_input(vk: u16, lparam: isize, sys: bool, up: bool) -> KeyInput {
    let lp = KeyLparam::parse(lparam);
    let mut keys = keyboard_state();
    let alt_released = up && [VK_MENU.0, VK_LMENU.0, VK_RMENU.0].contains(&vk);
    if sys && lp.alt_context && !pressed(&keys, VK_MENU) && !alt_released {
        // The message says Alt is down (context code) although the key state disagrees (a
        // synthetic message): report it as the left Alt, like the console would. The release
        // of Alt itself is exempt: Alt is no longer down then.
        keys[usize::from(VK_MENU.0)] |= 0x80;
        keys[usize::from(VK_LMENU.0)] |= 0x80;
    }
    let mods = KeyMods::resolve(
        pressed(&keys, VK_SHIFT),
        pressed(&keys, VK_CONTROL),
        pressed(&keys, VK_MENU),
        pressed(&keys, VK_RMENU) && pressed(&keys, VK_LCONTROL),
    );
    let control = ControlKeys {
        right_alt: pressed(&keys, VK_RMENU),
        left_alt: pressed(&keys, VK_LMENU),
        right_ctrl: pressed(&keys, VK_RCONTROL),
        left_ctrl: pressed(&keys, VK_LCONTROL),
        shift: pressed(&keys, VK_SHIFT),
        num_lock: toggled(&keys, VK_NUMLOCK),
        scroll_lock: toggled(&keys, VK_SCROLL),
        caps_lock: toggled(&keys, VK_CAPITAL),
        extended: lp.extended,
    };
    KeyInput {
        vk,
        scan: lp.scan,
        mods,
        repeat: lp.repeat && !up,
        base_char: base_char(vk, lp.scan, mods.shift),
        extended: lp.extended,
        control: control.mask(),
        unicode: to_unicode(vk, lp.scan, &keys),
    }
}

/// The character `vk` produces with only Shift applied, without changing dead-key state.
fn base_char(vk: u16, scan: u16, shift: bool) -> Option<char> {
    let mut keys = [0u8; 256];
    if shift {
        keys[usize::from(VK_SHIFT.0)] = 0x80;
    }
    to_unicode(vk, scan, &keys).filter(|c| !c.is_control())
}

/// The single character `vk` produces with the key state `keys`, without changing dead-key
/// state; `None` for no character, a dead key or more than one character.
fn to_unicode(vk: u16, scan: u16, keys: &[u8; 256]) -> Option<char> {
    let mut buf = [0u16; 8];
    // SAFETY: plain query of the current thread's layout.
    let layout = unsafe { GetKeyboardLayout(0) };
    // SAFETY: valid key-state array and output buffer; TO_UNICODE_KEEP_STATE leaves the
    // kernel's dead-key state untouched.
    let n = unsafe {
        ToUnicodeEx(
            u32::from(vk),
            u32::from(scan),
            keys,
            &mut buf,
            TO_UNICODE_KEEP_STATE,
            Some(layout),
        )
    };
    let len = usize::try_from(n).ok().filter(|n| (1..=2).contains(n))?;
    let mut chars = char::decode_utf16(buf[..len].iter().copied());
    let c = chars.next()?.ok()?;
    chars.next().is_none().then_some(c)
}

fn loword(v: usize) -> u32 {
    u32::from(low_word(v))
}

fn hiword(v: usize) -> u32 {
    u32::from(low_word(v >> 16))
}

/// Alt+F4: auto-repeat is ignored. For the active window `DefWindowProcW` produces the close
/// (`SC_CLOSE` -> `WM_CLOSE`, honouring a disabled Close item). It ignores Alt+F4 for an
/// inactive window, which only synthetic messages can reach, so there we send `SC_CLOSE`
/// ourselves after the same Close-item check.
fn alt_f4(hwnd: HWND, lparam: isize) -> Option<LRESULT> {
    if KeyLparam::parse(lparam).repeat {
        return Some(LRESULT(0));
    }
    // SAFETY: plain query of this thread's active window.
    if unsafe { GetActiveWindow() } == hwnd {
        return None;
    }
    if close_item_enabled(hwnd) {
        // SAFETY: a window owned by this thread; no pointers.
        unsafe {
            SendMessageW(
                hwnd,
                WM_SYSCOMMAND,
                Some(WPARAM(SC_CLOSE as usize)),
                Some(LPARAM(0)),
            )
        };
    }
    Some(LRESULT(0))
}

fn close_item_enabled(hwnd: HWND) -> bool {
    // SAFETY: a window owned by this thread; `false` returns its (possibly new) system menu.
    let menu = unsafe { GetSystemMenu(hwnd, false) };
    if menu.is_invalid() {
        return true;
    }
    // SAFETY: a valid menu handle; SC_CLOSE is looked up by command.
    let state = unsafe { GetMenuState(menu, SC_CLOSE, MF_BYCOMMAND) };
    state == u32::MAX || state & (MF_GRAYED.0 | MF_DISABLED.0) == 0
}

/// Alt+F4 (close) and Alt+Space (system menu) stay with `DefWindowProcW`.
fn is_system_shortcut(vk: u16, lparam: isize) -> bool {
    (vk == VK_F4.0 || vk == VK_SPACE.0) && KeyLparam::parse(lparam).alt_context
}

fn dpi_changed(state: &State, hwnd: HWND, wp: usize, lparam: LPARAM) {
    // Pushed before applying the rectangle so the app sees the new DPI before the
    // Resized that SetWindowPos produces.
    state.push(WindowEvent::DpiChanged { dpi: loword(wp) });
    let suggested = lparam.0 as *const RECT;
    if !suggested.is_null() {
        // SAFETY: WM_DPICHANGED always arrives through a synchronous send (the system
        // refuses to post it, see the test `posted_dpi_change_is_refused`) whose
        // non-null lParam points to the suggested RECT, alive for the whole send.
        // Unaligned read: nothing guarantees a sender's alignment.
        let rect = unsafe { suggested.read_unaligned() };
        // SAFETY: a window owned by this thread; no pointers.
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                None,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }
}

fn enter_modal(state: &State, hwnd: HWND) {
    let depth = state.modal_depth.get();
    state.modal_depth.set(depth.saturating_add(1));
    if depth == 0 {
        // SAFETY: a window owned by this thread; no callback (WM_TIMER is posted).
        let _ = unsafe { SetTimer(Some(hwnd), MODAL_TIMER_ID, MODAL_TIMER_MS, None) };
    }
}

fn exit_modal(state: &State, hwnd: HWND) {
    let depth = state.modal_depth.get().saturating_sub(1);
    state.modal_depth.set(depth);
    if depth == 0 {
        // SAFETY: a window owned by this thread; the timer may already be gone.
        let _ = unsafe { KillTimer(Some(hwnd), MODAL_TIMER_ID) };
    }
}

/// How far one wheel notch scrolls, read from `SPI_GETWHEELSCROLLLINES` on every call (the user
/// can change it at any time). `WHEEL_PAGESCROLL` gives [`WheelLines::Page`]; a failure gives
/// three lines, the Windows default.
#[must_use]
pub fn wheel_scroll_lines() -> WheelLines {
    let mut lines = 0u32;
    // SAFETY: SPI_GETWHEELSCROLLLINES writes one UINT through the pointer, which points to
    // `lines` and is valid for the whole call.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some((&raw mut lines).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    WheelLines::from_setting(read.is_ok().then_some(lines))
}

/// The signed point in a mouse message's lParam (`GET_X_LPARAM`, `GET_Y_LPARAM`): negative
/// while the capture holds the pointer left of or above the client area.
fn lparam_point(lparam: isize) -> (i32, i32) {
    // Reinterpret the bits; the point is in the low 32.
    #[allow(clippy::cast_sign_loss)]
    let bits = lparam as usize;
    (
        i32::from(low_word(bits).cast_signed()),
        i32::from(low_word(bits >> 16).cast_signed()),
    )
}

/// Modifiers of a mouse message: Shift and Ctrl from its `MK_*` flags, Alt from the key state
/// (mouse messages carry no Alt flag). `AltGr` is never reported for the mouse.
fn mouse_mods(wp: usize) -> KeyMods {
    let flags = low_word(wp);
    KeyMods {
        shift: flags & MK_SHIFT != 0,
        ctrl: flags & MK_CONTROL != 0,
        alt: key_down(VK_MENU.0),
        alt_gr: false,
    }
}

/// The button of a button message and whether it went down.
fn button_message(msg: u32) -> Option<(MouseButton, bool)> {
    Some(match msg {
        WM_LBUTTONDOWN => (MouseButton::Left, true),
        WM_LBUTTONUP => (MouseButton::Left, false),
        WM_MBUTTONDOWN => (MouseButton::Middle, true),
        WM_MBUTTONUP => (MouseButton::Middle, false),
        WM_RBUTTONDOWN => (MouseButton::Right, true),
        WM_RBUTTONUP => (MouseButton::Right, false),
        _ => return None,
    })
}

/// The current system double-click rules (read per press: the user can change them).
fn click_rules() -> ClickRules {
    // SAFETY: plain queries.
    let (time_ms, dx, dy) = unsafe {
        (
            GetDoubleClickTime(),
            GetSystemMetrics(SM_CXDOUBLECLK),
            GetSystemMetrics(SM_CYDOUBLECLK),
        )
    };
    ClickRules { time_ms, dx, dy }
}

fn has_capture(hwnd: HWND) -> bool {
    // SAFETY: plain query of this thread's capture.
    let capture = unsafe { GetCapture() };
    capture == hwnd
}

fn release_capture(hwnd: HWND) {
    if has_capture(hwnd) {
        // SAFETY: releases this thread's capture, which `hwnd` holds. It sends
        // WM_CAPTURECHANGED, which finds no button held by then. A failure leaves the capture
        // until the next click or focus change.
        let _ = unsafe { ReleaseCapture() };
    }
}

fn client_contains(hwnd: HWND, x: i32, y: i32) -> bool {
    let mut rect = RECT::default();
    // SAFETY: valid out pointer; a failure counts as inside, so no timer is started.
    if unsafe { GetClientRect(hwnd, &raw mut rect) }.is_err() {
        return true;
    }
    (rect.left..rect.right).contains(&x) && (rect.top..rect.bottom).contains(&y)
}

/// Starts or stops the drag timer so that it runs exactly while a held button keeps the capture
/// with the pointer outside the client area.
fn update_drag_timer(state: &State, hwnd: HWND, captured: bool, inside: bool) {
    let mut drag = state.drag.get();
    let change = drag.update(captured, inside);
    state.drag.set(drag);
    match change {
        TimerChange::Start => {
            // SAFETY: a window owned by this thread; no callback (WM_TIMER is posted).
            if unsafe { SetTimer(Some(hwnd), DRAG_TIMER_ID, DRAG_TIMER_MS, None) } == 0 {
                // No timer: only the repeated moves (auto-scroll) are lost.
                state.drag.set(DragTimer::default());
            }
        }
        TimerChange::Stop => {
            // SAFETY: a window owned by this thread; the timer may already be gone.
            let _ = unsafe { KillTimer(Some(hwnd), DRAG_TIMER_ID) };
        }
        TimerChange::Keep => {}
    }
}

/// Re-evaluates the drag timer for the pointer at (`x`, `y`).
fn track_pointer(state: &State, hwnd: HWND, x: i32, y: i32) {
    let captured = state.buttons.get().any() && has_capture(hwnd);
    let inside = client_contains(hwnd, x, y);
    update_drag_timer(state, hwnd, captured, inside);
}

fn mouse_button(state: &State, hwnd: HWND, button: MouseButton, down: bool, wp: usize, lp: isize) {
    let (x, y) = lparam_point(lp);
    let mods = mouse_mods(wp);
    state.pointer.set(Pointer { x, y, mods });
    let mut held = state.buttons.get();
    if down {
        if !held.any() {
            // Taken before the button is recorded, so a WM_CAPTURECHANGED that SetCapture sends
            // finds nothing to cancel. The result is the previous capture window.
            // SAFETY: a window owned by this thread.
            let _ = unsafe { SetCapture(hwnd) };
        }
        held.set(button, true);
        state.buttons.set(held);
        let mut counter = state.clicks.get();
        // SAFETY: plain query of the current message's time.
        let now_ms = unsafe { GetMessageTime() }.cast_unsigned();
        let clicks = counter.on_down(button, x, y, now_ms, click_rules());
        state.clicks.set(counter);
        state.push(WindowEvent::MouseDown {
            button,
            x,
            y,
            mods,
            clicks,
        });
    } else {
        if !held.get(button) {
            // Pressed elsewhere, or the press was cancelled: no release to report.
            return;
        }
        held.set(button, false);
        state.buttons.set(held);
        state.push(WindowEvent::MouseUp { button, x, y, mods });
        if !held.any() {
            release_capture(hwnd);
        }
    }
    track_pointer(state, hwnd, x, y);
}

fn mouse_move(state: &State, hwnd: HWND, wp: usize, lp: isize) {
    let (x, y) = lparam_point(lp);
    let mods = mouse_mods(wp);
    state.pointer.set(Pointer { x, y, mods });
    track_pointer(state, hwnd, x, y);
    let event = MoveEvent {
        x,
        y,
        mods,
        buttons: state.buttons.get(),
    };
    // The system re-sends unchanged moves (e.g. when windows change above a still pointer).
    if state.last_move.get() != Some(event) {
        state.last_move.set(Some(event));
        state.push(event.event());
    }
}

/// A drag timer tick: repeats the last pointer move so the app can auto-scroll.
fn drag_tick(state: &State) {
    let buttons = state.buttons.get();
    if !state.drag.get().running() || !buttons.any() {
        return; // a stale or spoofed WM_TIMER
    }
    let Pointer { x, y, mods } = state.pointer.get();
    let event = MoveEvent {
        x,
        y,
        mods,
        buttons,
    };
    state.last_move.set(Some(event));
    state.push(event.event());
}

fn mouse_wheel(state: &State, hwnd: HWND, wp: usize, lp: isize) {
    let (x, y) = lparam_point(lp);
    let mut point = POINT { x, y };
    // SAFETY: a window owned by this thread and a valid in/out pointer.
    if !unsafe { ScreenToClient(hwnd, &raw mut point) }.as_bool() {
        return;
    }
    state.push(WindowEvent::Wheel {
        x: point.x,
        y: point.y,
        mods: mouse_mods(wp),
        delta: low_word(wp >> 16).cast_signed(),
    });
}

/// The capture or the focus was lost with buttons held: forget them, report the cancel, stop
/// the drag timer and give the capture back if this window still holds it (a spoof).
fn cancel_press(state: &State, hwnd: HWND) {
    if !state.buttons.get().any() {
        return;
    }
    state.buttons.set(MouseButtons::default());
    state.push(WindowEvent::MouseCancel);
    update_drag_timer(state, hwnd, false, true);
    release_capture(hwnd);
}

/// A key press or release; `None` means "pass to `DefWindowProcW`".
fn key_message(state: &State, hwnd: HWND, msg: u32, vk: u16, lparam: isize) -> Option<LRESULT> {
    let sys = msg == WM_SYSKEYDOWN || msg == WM_SYSKEYUP;
    let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
    if sys && is_system_shortcut(vk, lparam) {
        if vk == VK_F4.0 && !up {
            return alt_f4(hwnd, lparam);
        }
        return None;
    }
    let key = key_input(vk, lparam, sys, up);
    // A WM_SYSKEYUP is not passed on either, so a lone Alt or F10 does not enter menu mode.
    state.push(if up {
        WindowEvent::KeyUp(key)
    } else {
        WindowEvent::Key(key)
    });
    Some(LRESULT(0))
}

/// Handles a message for `state`; `None` means "pass to `DefWindowProcW`".
fn handle(state: &State, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let wp = wparam.0;
    match msg {
        WM_WAKE => {
            state.wake.clear_pending();
            state.push(WindowEvent::Wake);
            state.drive_modal();
        }
        m if m == state.marker => {
            // The marker's payload is the low 32 bits of wParam.
            #[allow(clippy::cast_possible_truncation)]
            state.push(WindowEvent::Marker(wp as u32));
        }
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
            return key_message(state, hwnd, msg, low_word(wp), lparam.0);
        }
        // No system composition window: the app draws the provisional text itself.
        WM_IME_STARTCOMPOSITION => {}
        WM_IME_COMPOSITION => {
            // lParam carries only the GCS_* flags (low 32 bits); the strings are read from the
            // window's own input context. Not passed to DefWindowProcW, so the confirmed text
            // does not come back as WM_IME_CHAR/WM_CHAR.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let flags = lparam.0 as u32;
            for event in crate::ime::composition_events(hwnd, flags) {
                state.push(event);
            }
        }
        WM_IME_ENDCOMPOSITION => state.push(WindowEvent::ImeEnd),
        WM_CHAR | WM_SYSCHAR => {
            let unit = low_word(wp);
            if msg == WM_SYSCHAR && unit == u16::from(b' ') {
                // Alt+Space: DefWindowProcW opens the system menu.
                return None;
            }
            if let Some(c) = state.utf16.borrow_mut().push(unit) {
                state.push(WindowEvent::Text(c));
            }
        }
        WM_SETFOCUS => state.push(WindowEvent::Focus(true)),
        WM_KILLFOCUS => {
            cancel_press(state, hwnd);
            state.push(WindowEvent::Focus(false));
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_RBUTTONDOWN
        | WM_RBUTTONUP => {
            if let Some((button, down)) = button_message(msg) {
                mouse_button(state, hwnd, button, down, wp, lparam.0);
            }
        }
        WM_MOUSEMOVE => mouse_move(state, hwnd, wp, lparam.0),
        WM_MOUSEWHEEL => mouse_wheel(state, hwnd, wp, lparam.0),
        WM_CAPTURECHANGED => cancel_press(state, hwnd),
        WM_SETCURSOR => {
            // The hit-test code is the low word of lParam; wParam is the window under the
            // pointer (this one: it has no children).
            #[allow(clippy::cast_sign_loss)]
            let hit = u32::from(low_word(lparam.0 as usize));
            if hit != HTCLIENT || wp != hwnd.0 as usize {
                return None;
            }
            // SAFETY: a shared system cursor loaded once, never freed.
            let _ = unsafe { SetCursor(Some(HCURSOR(state.ibeam as *mut c_void))) };
            return Some(LRESULT(1));
        }
        WM_SIZE => {
            if wp == SIZE_MINIMIZED as usize {
                state.push(WindowEvent::Minimized);
            } else {
                // lParam carries the client size in its low and high words.
                #[allow(clippy::cast_sign_loss)]
                let size = lparam.0 as usize;
                state.push(WindowEvent::Resized {
                    width_px: loword(size),
                    height_px: hiword(size),
                });
            }
            state.drive_modal();
        }
        WM_DPICHANGED => dpi_changed(state, hwnd, wp, lparam),
        WM_ERASEBKGND => return Some(LRESULT(1)),
        WM_PAINT => {
            // Nothing is drawn with GDI; validating stops WM_PAINT from repeating.
            // SAFETY: a window owned by this thread; a null rect validates the client area.
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            state.drive_modal();
        }
        WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => enter_modal(state, hwnd),
        WM_EXITSIZEMOVE | WM_EXITMENULOOP => exit_modal(state, hwnd),
        WM_TIMER if wp == MODAL_TIMER_ID => state.drive_modal(),
        WM_TIMER if wp == DRAG_TIMER_ID => drag_tick(state),
        WM_CLOSE => state.push(WindowEvent::CloseRequested),
        _ => return None,
    }
    Some(LRESULT(0))
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        // SAFETY: plain query; no pointers.
        let detached = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } == 0;
        // SAFETY: plain query of this thread's message state.
        let fresh = detached && !unsafe { InSendMessage() }.as_bool();
        let creating = if fresh {
            CREATING.with(|c| c.replace(ptr::null()))
        } else {
            ptr::null()
        };
        if creating.is_null() {
            // A spoof (see "Spoofable messages"): lParam may point anywhere, so it is not
            // handed to DefWindowProcW either. The result is ignored for a live window.
            return LRESULT(0);
        }
        // SAFETY: a window of this thread; `creating` is the live `State` of the
        // `Window::create` that is waiting in CreateWindowExW for this window.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, creating as isize) };
        // SAFETY: forwarding the original arguments of the system's own WM_NCCREATE.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: GWLP_USERDATA holds either 0 or the `State` stored in WM_NCCREATE, which lives
    // until WM_NCDESTROY clears it (or until Drop detaches it).
    let state = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State).as_ref() };
    let Some(state) = state else {
        // SAFETY: forwarding the original arguments.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    if msg == WM_NCDESTROY {
        // Possibly spoofed (see "Spoofable messages"): detaching is safe either way.
        state.destroyed.set(true);
        state.wake.detach();
        // SAFETY: a window of this thread; after this the state is unreachable from here.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        // SAFETY: forwarding the original arguments.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    match handle(state, hwnd, msg, wparam, lparam) {
        Some(result) => result,
        // SAFETY: forwarding the original arguments.
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
