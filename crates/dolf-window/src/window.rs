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
//! - The registered test command (`"DolfTerm.TestCommand"`): registered and turned into an
//!   event only in debug builds whose window asked for it (`WindowOptions::test_commands`);
//!   otherwise it is an unknown message and goes to `DefWindowProcW`.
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

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::fmt;
use std::ptr::{self, NonNull};
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::COLORREF;
use windows::Win32::Foundation::{
    GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, GetMonitorInfoW, GetStockObject, HBRUSH, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, ScreenToClient, ValidateRect,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
    GetDpiForWindow, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, GetCapture, GetDoubleClickTime, GetKeyState, GetKeyboardLayout,
    GetKeyboardState, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
    ToUnicodeEx, TrackMouseEvent, VIRTUAL_KEY, VK_CAPITAL, VK_CONTROL, VK_F4, VK_LCONTROL,
    VK_LMENU, VK_MENU, VK_NUMLOCK, VK_RCONTROL, VK_RMENU, VK_SCROLL, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, ABM_GETSTATE, ABS_AUTOHIDE,
    APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, GWLP_USERDATA,
    GetClientRect, GetCursorPos, GetMenuState, GetMessageTime, GetSystemMenu, GetSystemMetrics,
    GetWindowLongPtrW, HCURSOR, HICON, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT,
    HTNOWHERE, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_IBEAM,
    IDC_SIZENS, IDC_SIZEWE, IMAGE_ICON, InSendMessage, IsWindow, IsZoomed, KillTimer,
    LR_DEFAULTCOLOR, LoadCursorW, LoadImageW, MF_BYCOMMAND, MF_DISABLED, MF_GRAYED, MINMAXINFO,
    RegisterClassExW, RegisterWindowMessageW, SC_CLOSE, SIZE_MINIMIZED, SM_CXDOUBLECLK, SM_CXFRAME,
    SM_CXICON, SM_CXPADDEDBORDER, SM_CXSMICON, SM_CYDOUBLECLK, SPI_GETWHEELSCROLLLINES,
    SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
    SYSTEM_METRICS_INDEX, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetCursor, SetTimer,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, SystemParametersInfoW,
    WINDOW_EX_STYLE, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DPICHANGED, WM_ENTERMENULOOP,
    WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITMENULOOP, WM_EXITSIZEMOVE, WM_GETMINMAXINFO,
    WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KEYUP,
    WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCCREATE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
    WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_PAINT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS, WM_SETICON, WM_SIZE, WM_SYSCHAR, WM_SYSCOMMAND,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASS_STYLES, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCWSTR, w};

use crate::chrome::{self, CaptionButton, ChromeRegions, ResizeCursor};
use crate::events::{ControlKeys, EventQueue, KeyLparam, Utf16Decoder, low_word};
use crate::mouse::{ClickCounter, ClickRules, DRAG_TIMER_MS, DragTimer, TimerChange, WheelLines};
use crate::waker::{WM_WAKE, WakeShared};
use crate::{KeyInput, KeyMods, MouseButton, MouseButtons, Waker, WindowEvent};

/// `WM_MOUSELEAVE` (winuser.h). The `windows` crate exports it only with the
/// `Win32_UI_Controls` feature, which this crate does not enable for one constant.
const WM_MOUSELEAVE: u32 = 0x02A3;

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
/// DPIs a `WM_DPICHANGED` may set for the frame and the icons (25 % to 2000 %); others come
/// only from a spoof and are ignored there.
const FRAME_DPI: std::ops::RangeInclusive<u32> = 24..=1920;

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
    /// The app draws the title bar: the system caption is removed (the client area reaches the
    /// top of the window), `WM_NCHITTEST` answers with [`Window::set_chrome_regions`] (with
    /// `HTMAXBUTTON` for Snap Layouts), the caption buttons report `CaptionHover` and
    /// `CaptionPressed` and act on release, the client area is at least 640 x 400 DIP and
    /// `Maximized` reports maximize and restore.
    pub custom_frame: bool,
    /// The id of an icon group in the executable's resources, used for the title bar, the
    /// taskbar and Alt+Tab at the window's DPI (reloaded when the DPI changes). A missing
    /// resource leaves the window without an icon; 0 is rejected.
    pub icon_resource: Option<u16>,
    /// Debug builds only: register `"DolfTerm.TestCommand"` and report it as
    /// [`WindowEvent::TestCommand`]. Release builds never register the message (the field is
    /// ignored there), so a posted one goes to `DefWindowProcW`.
    pub test_commands: bool,
}

/// Process-wide registration, done once.
struct Globals {
    hinstance: isize,
    marker: u32,
    /// The shared system I-beam cursor (`HCURSOR` bits; never freed).
    ibeam: isize,
    /// The shared system west-east and north-south resize cursors (`HCURSOR` bits).
    size_we: isize,
    size_ns: isize,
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
    // SAFETY: IDC_SIZEWE is a predefined system cursor; no instance is needed.
    let size_we = unsafe { LoadCursorW(None, IDC_SIZEWE) }
        .map_err(|e| WindowError::win32("LoadCursorW", &e))?;
    // SAFETY: IDC_SIZENS is a predefined system cursor; no instance is needed.
    let size_ns = unsafe { LoadCursorW(None, IDC_SIZENS) }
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
        size_we: size_we.0 as isize,
        size_ns: size_ns.0 as isize,
    })
}

/// The id of `"DolfTerm.TestCommand"` when `enabled` in a debug build; `None` otherwise.
#[cfg(debug_assertions)]
fn test_command_message(enabled: bool) -> Result<Option<u32>, WindowError> {
    if !enabled {
        return Ok(None);
    }
    // SAFETY: a NUL-terminated wide string literal.
    let id = unsafe { RegisterWindowMessageW(w!("DolfTerm.TestCommand")) };
    if id == 0 {
        return Err(WindowError::last_error("RegisterWindowMessageW"));
    }
    Ok(Some(id))
}

/// Release builds never register the test command.
#[cfg(not(debug_assertions))]
#[allow(clippy::unnecessary_wraps)] // same signature as the debug version
fn test_command_message(_enabled: bool) -> Result<Option<u32>, WindowError> {
    Ok(None)
}

/// Per-window state, shared by the [`Window`] and its window procedure (through
/// `GWLP_USERDATA`). Only touched on the window's thread.
pub(crate) struct State {
    events: RefCell<EventQueue>,
    utf16: RefCell<Utf16Decoder>,
    destroyed: Cell<bool>,
    wake: Arc<WakeShared>,
    marker: u32,
    /// The registered `"DolfTerm.TestCommand"` (debug builds with
    /// [`WindowOptions::test_commands`] only); `None` otherwise.
    test_command: Option<u32>,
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
    /// The west-east and north-south resize cursors (`HCURSOR` bits).
    size_cursors: (isize, isize),
    /// Buttons pressed in this window and not yet released or cancelled; the window holds the
    /// mouse capture while any is set.
    buttons: Cell<MouseButtons>,
    clicks: Cell<ClickCounter>,
    drag: Cell<DragTimer>,
    /// Client position and modifiers of the last mouse message (repeated by the drag timer).
    pointer: Cell<Pointer>,
    /// The last `MouseMove` queued; an identical one from `WM_MOUSEMOVE` is dropped.
    last_move: Cell<Option<MoveEvent>>,
    /// The custom title bar (fixed at creation); see [`WindowOptions::custom_frame`].
    custom_frame: bool,
    /// The app's title-bar regions (custom frame only).
    regions: RefCell<ChromeRegions>,
    /// The DPI of the last `WM_DPICHANGED`, which the frame thickness and minimum size are
    /// computed at; 0 until the first one (then the window's DPI is asked).
    dpi: Cell<u32>,
    /// The caption button under the pointer, as last reported.
    hover: Cell<Option<CaptionButton>>,
    /// The caption button pressed and not yet released or cleared (S16).
    pressed: Cell<Option<CaptionButton>>,
    /// A `TME_NONCLIENT | TME_LEAVE` request is pending (until `WM_NCMOUSELEAVE`).
    nc_tracking: Cell<bool>,
    /// A client `TME_LEAVE` request is pending (until `WM_MOUSELEAVE`).
    client_tracking: Cell<bool>,
    /// Maximized, as last reported by `Maximized`.
    maximized: Cell<bool>,
    /// The icon resource id and the icons loaded from it.
    icon_resource: Option<u16>,
    icons: RefCell<Icons>,
}

/// An icon this window loaded and owns; destroyed on drop.
#[derive(Debug)]
struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        // SAFETY: an icon loaded with LoadImageW (not shared) that only this value owns. A
        // window still showing it (only if destroying the window failed) just loses it.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// The big (`ICON_BIG`) and small (`ICON_SMALL`) icons set on the window.
#[derive(Debug, Default)]
struct Icons {
    big: Option<OwnedIcon>,
    small: Option<OwnedIcon>,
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

    /// The DPI the custom frame is computed at.
    fn frame_dpi(&self, hwnd: HWND) -> u32 {
        match self.dpi.get() {
            0 => window_dpi(hwnd),
            dpi => dpi,
        }
    }

    /// Records the hovered caption button, queuing `CaptionHover` if it changed.
    fn set_hover(&self, button: Option<CaptionButton>) {
        if self.hover.replace(button) != button {
            self.push(WindowEvent::CaptionHover(button));
        }
    }

    /// Records the pressed caption button, queuing `CaptionPressed` if it changed.
    fn set_pressed(&self, button: Option<CaptionButton>) {
        if self.pressed.replace(button) != button {
            self.push(WindowEvent::CaptionPressed(button));
        }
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
        if opts.icon_resource == Some(0) {
            return Err(WindowError::InvalidOptions("icon resource id 0"));
        }
        let globals = globals()?;
        let test_command = test_command_message(opts.test_commands)?;
        let title: Vec<u16> = opts.title.encode_utf16().chain(Some(0)).collect();
        let wake = Arc::new(WakeShared::default());
        let state = NonNull::from(Box::leak(Box::new(State {
            events: RefCell::new(EventQueue::default()),
            utf16: RefCell::new(Utf16Decoder::default()),
            destroyed: Cell::new(false),
            wake: Arc::clone(&wake),
            marker: globals.marker,
            test_command,
            driver: Cell::new(None),
            delivering: Cell::new(false),
            modal_depth: Cell::new(0),
            panic: RefCell::new(None),
            ibeam: globals.ibeam,
            size_cursors: (globals.size_we, globals.size_ns),
            buttons: Cell::new(MouseButtons::default()),
            clicks: Cell::new(ClickCounter::default()),
            drag: Cell::new(DragTimer::default()),
            pointer: Cell::new(Pointer::default()),
            last_move: Cell::new(None),
            custom_frame: opts.custom_frame,
            regions: RefCell::new(ChromeRegions::default()),
            dpi: Cell::new(0),
            hover: Cell::new(None),
            pressed: Cell::new(None),
            nc_tracking: Cell::new(false),
            client_tracking: Cell::new(false),
            maximized: Cell::new(false),
            icon_resource: opts.icon_resource,
            icons: RefCell::new(Icons::default()),
        })));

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

/// The dark title bar and, for a custom frame, the black caption colour.
fn set_dwm_attributes(hwnd: HWND, custom_frame: bool) -> Result<(), WindowError> {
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
    if custom_frame {
        let black = COLORREF(0);
        // SAFETY: the attribute is a COLORREF and the pointer/size describe `black`. Only
        // cosmetic (the frame's caption colour), so a failure is ignored.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                std::ptr::from_ref(&black).cast(),
                u32::try_from(size_of::<COLORREF>()).unwrap_or(4),
            )
        };
    }
    Ok(())
}

/// The DPI of `hwnd` (96 for an invalid handle).
fn window_dpi(hwnd: HWND) -> u32 {
    // SAFETY: plain query; returns 0 for an invalid handle.
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => 96,
        dpi => dpi,
    }
}

/// The resize frame thickness of a custom-frame window at `dpi`.
fn frame_px(dpi: u32) -> i32 {
    // SAFETY: plain queries.
    let (frame, padding) = unsafe {
        (
            GetSystemMetricsForDpi(SM_CXFRAME, dpi),
            GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi),
        )
    };
    frame.saturating_add(padding).max(0)
}

/// Outer window size for a client area of `client_dip` at `dpi`. A custom frame has no caption:
/// only its frame is added (see [`chrome::client_insets`]).
fn outer_size(
    client_dip: (u32, u32),
    dpi: u32,
    custom_frame: bool,
) -> Result<(i32, i32), WindowError> {
    let width = chrome::scale(client_dip.0, dpi);
    let height = chrome::scale(client_dip.1, dpi);
    if custom_frame {
        let (left, top, right, bottom) = chrome::client_insets(false, frame_px(dpi));
        return Ok((
            width.saturating_add(left + right),
            height.saturating_add(top + bottom),
        ));
    }
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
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
    let dpi = loword(wp);
    // Pushed before applying the rectangle so the app sees the new DPI before the
    // Resized that SetWindowPos produces.
    state.push(WindowEvent::DpiChanged { dpi });
    if FRAME_DPI.contains(&dpi) {
        // Set before SetWindowPos, whose WM_NCCALCSIZE computes the frame at it.
        state.dpi.set(dpi);
        if let Some(id) = state.icon_resource {
            set_icons(state, hwnd, id, dpi);
        }
    }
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

/// Loads the icon group `id` of the executable at `size` x `size` pixels.
///
/// `LoadImageW` (user32), not `LoadIconWithScaleDown`: that one exists only in comctl32 v6,
/// which a process gets only with a manifest dependency on it. Without one (the test binaries,
/// and dolfterm.exe today) the import alone keeps the executable from loading
/// (`STATUS_ENTRYPOINT_NOT_FOUND`). `LoadImageW` picks the closest image of the group and
/// scales it; the app's icon carries the exact sizes asked for at 100 % to 200 %.
fn load_icon(id: u16, size: i32) -> windows::core::Result<OwnedIcon> {
    // SAFETY: a null module name returns the handle of the executable; nothing is freed.
    let module = unsafe { GetModuleHandleW(None) }?;
    // MAKEINTRESOURCEW: the id in the low word of a pointer that is never dereferenced as one.
    let name = PCWSTR(ptr::without_provenance(usize::from(id)));
    // SAFETY: an integer resource name of this module. Without LR_SHARED the icon is not
    // shared, so the caller owns it (OwnedIcon destroys it).
    let image = unsafe {
        LoadImageW(
            Some(HINSTANCE(module.0)),
            name,
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
    }?;
    Ok(OwnedIcon(HICON(image.0)))
}

/// Sets the big and small icons from the icon group `id` at `dpi`, destroying the icons they
/// replace. An icon that cannot be loaded keeps the previous one (none at first), and is
/// logged at `debug` with the resource id, the size and the error code only.
fn set_icons(state: &State, hwnd: HWND, id: u16, dpi: u32) {
    for (which, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
        let size = system_metric(metric, dpi);
        match load_icon(id, size) {
            Ok(icon) => {
                // SAFETY: a window owned by this thread and an icon that stays alive until it is
                // replaced here or the state is freed. WM_SETICON goes to DefWindowProcW.
                unsafe {
                    SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(which as usize)),
                        Some(LPARAM(icon.0.0 as isize)),
                    )
                };
                let mut icons = state.icons.borrow_mut();
                let slot = if which == ICON_BIG {
                    &mut icons.big
                } else {
                    &mut icons.small
                };
                // The replaced icon is no longer shown: dropping it destroys it.
                *slot = Some(icon);
            }
            Err(e) => tracing::debug!(
                resource = id,
                size,
                code = e.code().0,
                "window icon not loaded"
            ),
        }
    }
}

fn system_metric(metric: SYSTEM_METRICS_INDEX, dpi: u32) -> i32 {
    // SAFETY: plain query.
    unsafe { GetSystemMetricsForDpi(metric, dpi) }
}

fn is_zoomed(hwnd: HWND) -> bool {
    // SAFETY: plain query on a window of this thread.
    unsafe { IsZoomed(hwnd) }.as_bool()
}

/// The client-area size of `hwnd` (0 x 0 if it cannot be read).
fn client_extent(hwnd: HWND) -> (i32, i32) {
    let mut rect = RECT::default();
    // SAFETY: valid out pointer; an invalid handle only makes the call fail.
    if unsafe { GetClientRect(hwnd, &raw mut rect) }.is_err() {
        return (0, 0);
    }
    (rect.right - rect.left, rect.bottom - rect.top)
}

/// Which edges of the monitor of `hwnd` hold an auto-hide taskbar, as (left, top, right,
/// bottom). Asks the shell (`SHAppBarMessage`) only when some taskbar auto-hides; all `false`
/// if the monitor cannot be read.
fn autohide_edges(hwnd: HWND) -> (bool, bool, bool, bool) {
    let none = (false, false, false, false);
    let size = u32::try_from(std::mem::size_of::<APPBARDATA>()).unwrap_or(0);
    let mut query = APPBARDATA {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: a valid, sized APPBARDATA alive for the call.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &raw mut query) };
    if state & ABS_AUTOHIDE as usize == 0 {
        return none;
    }
    // SAFETY: any window handle; the default makes the call never fail.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: u32::try_from(std::mem::size_of::<MONITORINFO>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: a valid, sized out pointer; an invalid monitor only makes the call fail.
    if !unsafe { GetMonitorInfoW(monitor, &raw mut info) }.as_bool() {
        return none;
    }
    let on = |edge: u32| {
        let mut data = APPBARDATA {
            cbSize: size,
            uEdge: edge,
            rc: info.rcMonitor,
            ..Default::default()
        };
        // SAFETY: as above; the result is the bar's window handle, or 0 if there is none.
        unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &raw mut data) != 0 }
    };
    (on(ABE_LEFT), on(ABE_TOP), on(ABE_RIGHT), on(ABE_BOTTOM))
}

/// `WM_NCCALCSIZE` of a custom frame: takes [`chrome::client_insets`] off the proposed window
/// rectangle, and maximized also [`chrome::autohide_insets`] (so an auto-hide taskbar can still
/// come up). With wParam TRUE lParam points to `NCCALCSIZE_PARAMS`, whose first member is
/// that rectangle; with FALSE it points to the rectangle itself. Either way the first `RECT`
/// becomes the client area.
fn nc_calc_size(state: &State, hwnd: HWND, lparam: LPARAM) -> Option<LRESULT> {
    let rect = lparam.0 as *mut RECT;
    if rect.is_null() {
        return None;
    }
    let frame = frame_px(state.frame_dpi(hwnd));
    let maximized = is_zoomed(hwnd);
    let (mut l, mut t, mut r, mut b) = chrome::client_insets(maximized, frame);
    if maximized {
        let (left, top, right, bottom) = autohide_edges(hwnd);
        let gap = chrome::autohide_insets(left, top, right, bottom);
        (l, t, r, b) = (l + gap.0, t + gap.1, r + gap.2, b + gap.3);
    }
    // SAFETY: WM_NCCALCSIZE always arrives through a synchronous send (the system refuses to
    // post it, see the test `posted_pointer_messages_are_refused`, and marshals it across
    // processes) whose non-null lParam points to a writable RECT (alone or first in
    // NCCALCSIZE_PARAMS), alive for the whole send. Unaligned: nothing guarantees a sender's
    // alignment.
    let mut proposed = unsafe { rect.read_unaligned() };
    proposed.left = proposed.left.saturating_add(l);
    proposed.top = proposed.top.saturating_add(t);
    proposed.right = proposed.right.saturating_sub(r).max(proposed.left);
    proposed.bottom = proposed.bottom.saturating_sub(b).max(proposed.top);
    // SAFETY: as above.
    unsafe { rect.write_unaligned(proposed) };
    Some(LRESULT(0))
}

/// `WM_NCHITTEST` of a custom frame: the app's regions inside the client area; outside it only
/// the resize edges `DefWindowProcW` reports (S16).
fn nc_hit_test(state: &State, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let (x, y) = lparam_point(lparam.0);
    let mut point = POINT { x, y };
    // SAFETY: a window owned by this thread and a valid in/out pointer.
    let mapped = unsafe { ScreenToClient(hwnd, &raw mut point) }.as_bool();
    let client = client_extent(hwnd);
    if mapped && (0..client.0).contains(&point.x) && (0..client.1).contains(&point.y) {
        let frame = frame_px(state.frame_dpi(hwnd));
        let hit = chrome::hit_test(
            (point.x, point.y),
            client,
            &state.regions.borrow(),
            frame,
            is_zoomed(hwnd),
        );
        return LRESULT(isize::try_from(hit).unwrap_or_default());
    }
    // SAFETY: forwarding the original arguments.
    let system = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    let edge = u32::try_from(system.0).is_ok_and(|code| {
        [
            HTLEFT,
            HTRIGHT,
            HTTOP,
            HTTOPLEFT,
            HTTOPRIGHT,
            HTBOTTOM,
            HTBOTTOMLEFT,
            HTBOTTOMRIGHT,
        ]
        .contains(&code)
    });
    if edge {
        system
    } else {
        LRESULT(isize::try_from(HTNOWHERE).unwrap_or_default())
    }
}

/// The caption button of a non-client mouse message's wParam (its hit-test code).
fn caption_button(wp: usize) -> Option<CaptionButton> {
    u32::try_from(wp).ok().and_then(CaptionButton::from_hit)
}

/// `WM_NCMOUSEMOVE` of a custom frame: reports the hovered button and asks for the
/// `WM_NCMOUSELEAVE` that clears it. `DefWindowProcW` still sees the message (Snap Layouts).
fn nc_mouse_move(state: &State, hwnd: HWND, wp: usize) {
    state.set_hover(caption_button(wp));
    track_nc_leave(state, hwnd);
}

/// Asks for a `WM_NCMOUSELEAVE` (which clears the hover and the press) unless one is pending.
fn track_nc_leave(state: &State, hwnd: HWND) {
    if !state.nc_tracking.get() {
        let mut track = TRACKMOUSEEVENT {
            cbSize: u32::try_from(size_of::<TRACKMOUSEEVENT>()).unwrap_or(u32::MAX),
            dwFlags: TME_LEAVE | TME_NONCLIENT,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        // SAFETY: a window owned by this thread and a fully initialised TRACKMOUSEEVENT. A
        // failure only means the next move asks again.
        let tracking = unsafe { TrackMouseEvent(&raw mut track) }.is_ok();
        state.nc_tracking.set(tracking);
    }
}

/// Asks for the `WM_MOUSELEAVE` that reports the pointer leaving the client area, unless one
/// is pending. Only while the real pointer is in the client area and, with a custom frame, over
/// a part of it that hit-tests as `HTCLIENT`: for a move posted while the pointer is elsewhere
/// (or over the title bar's free space, which is `HTCAPTION`), the system would report a leave
/// at once.
fn track_client_leave(state: &State, hwnd: HWND) {
    if state.client_tracking.get() {
        return;
    }
    let mut point = POINT::default();
    // SAFETY: valid out pointers; a window owned by this thread.
    let inside = unsafe { GetCursorPos(&raw mut point) }.is_ok()
        // SAFETY: as above.
        && unsafe { ScreenToClient(hwnd, &raw mut point) }.as_bool()
        && client_contains(hwnd, point.x, point.y);
    if !inside {
        return;
    }
    if state.custom_frame {
        let hit = chrome::hit_test(
            (point.x, point.y),
            client_extent(hwnd),
            &state.regions.borrow(),
            frame_px(state.frame_dpi(hwnd)),
            is_zoomed(hwnd),
        );
        if hit != HTCLIENT {
            return;
        }
    }
    let mut track = TRACKMOUSEEVENT {
        cbSize: u32::try_from(size_of::<TRACKMOUSEEVENT>()).unwrap_or(u32::MAX),
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: a window owned by this thread and a fully initialised TRACKMOUSEEVENT. A
    // failure only means the next move asks again.
    let tracking = unsafe { TrackMouseEvent(&raw mut track) }.is_ok();
    state.client_tracking.set(tracking);
}

/// `WM_MOUSELEAVE`: the pointer left the client area.
fn mouse_leave(state: &State) {
    state.client_tracking.set(false);
    // A move back to the same point after the leave is a new one.
    state.last_move.set(None);
    state.push(WindowEvent::MouseLeave);
}

/// `WM_NCLBUTTONUP` over a caption button: acts only if this window recorded a press of that
/// same button (S16), then ends the press.
fn nc_button_up(state: &State, hwnd: HWND, button: CaptionButton) {
    let pressed = state.pressed.get();
    if pressed == Some(button) {
        match button {
            CaptionButton::Minimize => show(hwnd, SW_MINIMIZE),
            CaptionButton::Maximize => show(
                hwnd,
                if is_zoomed(hwnd) {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                },
            ),
            // The same path as WM_CLOSE: the app decides.
            CaptionButton::Close => state.push(WindowEvent::CloseRequested),
        }
    }
    state.set_pressed(None);
}

fn show(hwnd: HWND, cmd: windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD) {
    // SAFETY: a window owned by this thread. The return value is the previous visibility, not
    // an error.
    let _ = unsafe { ShowWindow(hwnd, cmd) };
}

/// `WM_GETMINMAXINFO` of a custom frame: the smallest window keeps a client area of
/// [`chrome::MIN_CLIENT_DIP`].
fn min_max_info(state: &State, hwnd: HWND, lparam: LPARAM) -> Option<LRESULT> {
    let info = lparam.0 as *mut MINMAXINFO;
    if info.is_null() {
        return None;
    }
    let dpi = state.frame_dpi(hwnd);
    let (w, h) = chrome::min_track_size(dpi, frame_px(dpi));
    // SAFETY: WM_GETMINMAXINFO always arrives through a synchronous send (the system refuses
    // to post it, see the test `posted_pointer_messages_are_refused`, and marshals it across
    // processes) whose non-null lParam points to a writable MINMAXINFO, alive for the whole
    // send. Unaligned: nothing guarantees a sender's alignment.
    let mut value = unsafe { info.read_unaligned() };
    value.ptMinTrackSize = POINT { x: w, y: h };
    // SAFETY: as above.
    unsafe { info.write_unaligned(value) };
    Some(LRESULT(0))
}

/// `WM_SETCURSOR` with a custom frame: the cursor the app's regions ask for (drag cursor,
/// resize zones, then the I-beam of the text area); the arrow when the pointer cannot be mapped.
fn custom_frame_cursor(state: &State, hwnd: HWND, hit: u32) -> chrome::CursorKind {
    let mut point = POINT::default();
    // SAFETY: valid out pointers; a window owned by this thread.
    let mapped = unsafe { GetCursorPos(&raw mut point) }.is_ok()
        // SAFETY: as above.
        && unsafe { ScreenToClient(hwnd, &raw mut point) }.as_bool();
    let regions = state.regions.borrow();
    if mapped {
        chrome::cursor_kind(hit, (point.x, point.y), &regions)
    } else if hit == HTCLIENT {
        // Without a position only the drag cursor can apply.
        regions
            .drag_cursor
            .map_or(chrome::CursorKind::Arrow, chrome::CursorKind::Resize)
    } else {
        chrome::CursorKind::Arrow
    }
}

/// `WM_SETCURSOR` over the client area: sets the cursor the window asks for. `None` leaves the
/// class arrow to `DefWindowProcW`.
fn set_cursor(state: &State, hwnd: HWND, hit: u32) -> Option<LRESULT> {
    let cursor = if state.custom_frame {
        match custom_frame_cursor(state, hwnd, hit) {
            chrome::CursorKind::Arrow => return None,
            chrome::CursorKind::IBeam => state.ibeam,
            chrome::CursorKind::Resize(ResizeCursor::WestEast) => state.size_cursors.0,
            chrome::CursorKind::Resize(ResizeCursor::NorthSouth) => state.size_cursors.1,
        }
    } else {
        state.ibeam
    };
    // SAFETY: a shared system cursor loaded once, never freed.
    let _ = unsafe { SetCursor(Some(HCURSOR(cursor as *mut c_void))) };
    Some(LRESULT(1))
}

/// The maximized state after a `WM_SIZE` (custom frame): queues `Maximized` when it changes.
/// It comes from the window (`IsZoomed`), not from the message's wParam, which any sender
/// chooses. A minimize keeps the state (restoring it returns to the same one).
fn track_maximized(state: &State, hwnd: HWND, wp: usize) {
    if wp == SIZE_MINIMIZED as usize {
        return;
    }
    let maximized = is_zoomed(hwnd);
    if state.maximized.replace(maximized) != maximized {
        state.push(WindowEvent::Maximized(maximized));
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
    track_client_leave(state, hwnd);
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
        m if Some(m) == state.test_command => {
            // The command's payload is the low 32 bits of wParam.
            #[allow(clippy::cast_possible_truncation)]
            state.push(WindowEvent::TestCommand(wp as u32));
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
            // A caption press ends too (S16); nothing is ever pressed without a custom frame.
            state.set_pressed(None);
            state.push(WindowEvent::Focus(false));
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_RBUTTONDOWN
        | WM_RBUTTONUP => {
            if let Some((button, down)) = button_message(msg) {
                mouse_button(state, hwnd, button, down, wp, lparam.0);
            }
        }
        WM_MOUSEMOVE => mouse_move(state, hwnd, wp, lparam.0),
        WM_MOUSELEAVE => mouse_leave(state),
        WM_MOUSEWHEEL => mouse_wheel(state, hwnd, wp, lparam.0),
        WM_CAPTURECHANGED => {
            cancel_press(state, hwnd);
            state.set_pressed(None);
        }
        WM_SETCURSOR => {
            // The hit-test code is the low word of lParam; wParam is the window under the
            // pointer (this one: it has no children).
            #[allow(clippy::cast_sign_loss)]
            let hit = u32::from(low_word(lparam.0 as usize));
            if hit != HTCLIENT || wp != hwnd.0 as usize {
                return None;
            }
            return set_cursor(state, hwnd, hit);
        }
        WM_SIZE => {
            if state.custom_frame {
                track_maximized(state, hwnd, wp);
            }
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
        _ if state.custom_frame => return custom_frame_message(state, hwnd, msg, wparam, lparam),
        _ => return None,
    }
    Some(LRESULT(0))
}

/// The non-client messages of a custom frame; `None` means "pass to `DefWindowProcW`".
fn custom_frame_message(
    state: &State,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    let wp = wparam.0;
    match msg {
        WM_NCCALCSIZE => nc_calc_size(state, hwnd, lparam),
        WM_NCHITTEST => Some(nc_hit_test(state, hwnd, msg, wparam, lparam)),
        WM_GETMINMAXINFO => min_max_info(state, hwnd, lparam),
        WM_NCMOUSEMOVE => {
            nc_mouse_move(state, hwnd, wp);
            None
        }
        WM_NCMOUSELEAVE => {
            state.nc_tracking.set(false);
            state.set_hover(None);
            // A press the pointer took out of the title bar is over (S16).
            state.set_pressed(None);
            None
        }
        // A double click on a button is its second press; on the caption DefWindowProcW
        // maximizes or restores.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            let button = caption_button(wp);
            state.set_pressed(button);
            if button.is_some() {
                // The leave that ends the press even if no move started the tracking.
                track_nc_leave(state, hwnd);
            }
            // DefWindowProcW would draw and track the classic caption buttons.
            button.map(|_| LRESULT(0))
        }
        WM_NCLBUTTONUP => {
            let Some(button) = caption_button(wp) else {
                state.set_pressed(None);
                return None;
            };
            nc_button_up(state, hwnd, button);
            Some(LRESULT(0))
        }
        _ => None,
    }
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
