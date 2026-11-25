//! The Win32 window and its window procedure.
//!
//! The window procedure never calls into the app: it translates messages into
//! [`WindowEvent`]s and queues them in the window's [`State`]; [`crate::run`] delivers them.
//! That keeps the app free of re-entrancy (a window call made by the app that sends messages
//! back, such as `SetWindowPos` or `DestroyWindow`, only queues events).
//!
//! Security (S5): messages the window does not know, `WM_COPYDATA` included, go to
//! `DefWindowProcW`. The message filter is never widened and files are never accepted.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::fmt;
use std::ptr::NonNull;
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
    GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, ToUnicodeEx, VK_CONTROL, VK_F4, VK_LCONTROL, VK_MENU, VK_RMENU,
    VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetClientRect, GetWindowLongPtrW, IDC_ARROW, IsWindow, LoadCursorW, RegisterClassExW,
    RegisterWindowMessageW, SC_CLOSE, SIZE_MINIMIZED, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOZORDER, SendMessageW, SetWindowLongPtrW, SetWindowPos, ShowWindow, WINDOW_EX_STYLE,
    WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS,
    WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_SETFOCUS, WM_SIZE, WM_SYSCHAR, WM_SYSCOMMAND,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCWSTR, w};

use crate::events::{KeyLparam, Utf16Decoder, low_word};
use crate::waker::{WM_WAKE, WakeShared};
use crate::{KeyInput, KeyMods, Waker, WindowEvent};

const CLASS_NAME: PCWSTR = w!("DolfTerm.Window");
const STYLE: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE = WS_OVERLAPPEDWINDOW;
const EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0);
/// Largest accepted client size per axis, in DIP.
const MAX_CLIENT_DIP: u32 = 16_384;
/// `ToUnicodeEx` flag: do not change the keyboard state (dead keys); Windows 10 1607+.
const TO_UNICODE_KEEP_STATE: u32 = 1 << 2;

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
    let class = WNDCLASSEXW {
        cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(u32::MAX),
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
    })
}

/// Per-window state, shared by the [`Window`] and its window procedure (through
/// `GWLP_USERDATA`). Only touched on the window's thread.
pub(crate) struct State {
    events: RefCell<VecDeque<WindowEvent>>,
    utf16: RefCell<Utf16Decoder>,
    destroyed: Cell<bool>,
    wake: Arc<WakeShared>,
    marker: u32,
}

impl State {
    fn push(&self, event: WindowEvent) {
        let mut events = self.events.borrow_mut();
        // Several pending wakes reach the app as one.
        if event == WindowEvent::Wake && events.contains(&WindowEvent::Wake) {
            return;
        }
        events.push_back(event);
    }

    pub(crate) fn pop(&self) -> Option<WindowEvent> {
        self.events.borrow_mut().pop_front()
    }

    pub(crate) fn destroyed(&self) -> bool {
        self.destroyed.get()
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
            events: RefCell::new(VecDeque::new()),
            utf16: RefCell::new(Utf16Decoder::default()),
            destroyed: Cell::new(false),
            wake: Arc::clone(&wake),
            marker: globals.marker,
        })));

        // SAFETY: plain query.
        let system_dpi = unsafe { GetDpiForSystem() };
        let created = outer_size(opts.client_dip, system_dpi).and_then(|(ow, oh)| {
            // SAFETY: the class is registered, `title` is NUL-terminated and outlives the call,
            // and the create parameter is the live `State` the window procedure adopts in
            // WM_NCCREATE.
            unsafe {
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
                    Some(state.as_ptr().cast_const().cast()),
                )
            }
            .map_err(|e| WindowError::win32("CreateWindowExW", &e))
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

    /// A handle that wakes this window's run loop from any thread.
    #[must_use]
    pub fn waker(&self) -> Waker {
        Waker::new(Arc::clone(&self.wake))
    }

    /// Destroys the window (idempotent). A running [`crate::run`] returns afterwards.
    pub fn close(&self) {
        if !self.state().destroyed() {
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
        // SAFETY: plain query on our own handle.
        if unsafe { IsWindow(Some(self.hwnd)) }.as_bool() && !self.state().destroyed() {
            // DestroyWindow failed: detach the state so the window procedure cannot reach it.
            // SAFETY: a window of this thread; storing 0 makes the procedure fall through to
            // DefWindowProcW.
            unsafe { SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0) };
        }
        self.wake.detach();
        // SAFETY: allocated in `create` with Box; the window procedure no longer references it
        // (WM_NCDESTROY or the line above cleared GWLP_USERDATA) and this is the only owner.
        drop(unsafe { Box::from_raw(self.state.as_ptr()) });
    }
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

fn key_input(vk: u16, lparam: isize, sys: bool) -> KeyInput {
    let lp = KeyLparam::parse(lparam);
    let mods = KeyMods::resolve(
        key_down(VK_SHIFT.0),
        key_down(VK_CONTROL.0),
        key_down(VK_MENU.0) || (sys && lp.alt_context),
        key_down(VK_RMENU.0) && key_down(VK_LCONTROL.0),
    );
    KeyInput {
        vk,
        scan: lp.scan,
        mods,
        repeat: lp.repeat,
        base_char: base_char(vk, lp.scan, mods.shift),
    }
}

/// The character `vk` produces with only Shift applied, without changing dead-key state.
fn base_char(vk: u16, scan: u16, shift: bool) -> Option<char> {
    let mut keys = [0u8; 256];
    if shift {
        keys[usize::from(VK_SHIFT.0)] = 0x80;
    }
    let mut buf = [0u16; 8];
    // SAFETY: plain query of the current thread's layout.
    let layout = unsafe { GetKeyboardLayout(0) };
    // SAFETY: valid key-state array and output buffer; TO_UNICODE_KEEP_STATE leaves the
    // kernel's dead-key state untouched.
    let n = unsafe {
        ToUnicodeEx(
            u32::from(vk),
            u32::from(scan),
            &keys,
            &mut buf,
            TO_UNICODE_KEEP_STATE,
            Some(layout),
        )
    };
    let len = usize::try_from(n).ok().filter(|n| (1..=2).contains(n))?;
    let mut chars = char::decode_utf16(buf[..len].iter().copied());
    let c = chars.next()?.ok()?;
    (chars.next().is_none() && !c.is_control()).then_some(c)
}

fn loword(v: usize) -> u32 {
    u32::from(low_word(v))
}

fn hiword(v: usize) -> u32 {
    u32::from(low_word(v >> 16))
}

/// Alt+F4 (close) and Alt+Space (system menu) stay with `DefWindowProcW`.
fn is_system_shortcut(vk: u16, lparam: isize) -> bool {
    (vk == VK_F4.0 || vk == VK_SPACE.0) && KeyLparam::parse(lparam).alt_context
}

/// Handles a message for `state`; `None` means "pass to `DefWindowProcW`".
fn handle(state: &State, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let wp = wparam.0;
    match msg {
        WM_WAKE => {
            state.wake.clear_pending();
            state.push(WindowEvent::Wake);
        }
        m if m == state.marker => {
            // The marker's payload is the low 32 bits of wParam.
            #[allow(clippy::cast_possible_truncation)]
            state.push(WindowEvent::Marker(wp as u32));
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = low_word(wp);
            if msg == WM_SYSKEYDOWN && is_system_shortcut(vk, lparam.0) {
                if vk == VK_F4.0 {
                    // DefWindowProcW only turns Alt+F4 into SC_CLOSE for the active window;
                    // sending SC_CLOSE here takes the same DefWindowProcW path (SC_CLOSE ->
                    // WM_CLOSE) and does not depend on activation.
                    // SAFETY: a window owned by this thread; no pointers.
                    unsafe {
                        SendMessageW(
                            hwnd,
                            WM_SYSCOMMAND,
                            Some(WPARAM(SC_CLOSE as usize)),
                            Some(LPARAM(0)),
                        )
                    };
                    return Some(LRESULT(0));
                }
                return None;
            }
            state.push(WindowEvent::Key(key_input(
                vk,
                lparam.0,
                msg == WM_SYSKEYDOWN,
            )));
        }
        WM_SYSKEYUP => {
            let vk = low_word(wp);
            if is_system_shortcut(vk, lparam.0) {
                return None;
            }
            // Swallowed so that a lone Alt or F10 does not enter menu mode.
        }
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
        WM_KILLFOCUS => state.push(WindowEvent::Focus(false)),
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
        }
        WM_DPICHANGED => {
            // Pushed before applying the rectangle so the app sees the new DPI before the
            // Resized that SetWindowPos produces.
            state.push(WindowEvent::DpiChanged { dpi: loword(wp) });
            // SAFETY: WM_DPICHANGED always arrives through a synchronous send with lParam
            // pointing to the suggested RECT (the system refuses to post it, see the test
            // `posted_dpi_change_is_refused`), and the sender's RECT outlives the send.
            let rect = unsafe { *(lparam.0 as *const RECT) };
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
        WM_ERASEBKGND => return Some(LRESULT(1)),
        WM_PAINT => {
            // Nothing is drawn with GDI; validating stops WM_PAINT from repeating.
            // SAFETY: a window owned by this thread; a null rect validates the client area.
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
        }
        WM_CLOSE => state.push(WindowEvent::CloseRequested),
        WM_DESTROY => {
            state.destroyed.set(true);
            state.wake.detach();
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        // SAFETY: for WM_NCCREATE, lParam points to the CREATESTRUCTW of CreateWindowExW, whose
        // create parameter is the `State` allocated in `Window::create`.
        unsafe {
            let create = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        // SAFETY: forwarding the original arguments.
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
