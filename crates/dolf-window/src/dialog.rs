//! Modal message boxes: owned by the window ([`Window::confirm`], [`Window::notify`]) or
//! ownerless ([`show_error`], [`show_info`], [`ask`]).

use std::ffi::c_void;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IDOK, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING,
    MB_OK, MB_OKCANCEL, MB_SETFOREGROUND, MB_YESNO, MESSAGEBOX_RESULT, MESSAGEBOX_STYLE,
    MessageBoxW,
};
use windows::core::PCWSTR;

use crate::Window;
use crate::window::wide_until_nul;

/// `MessageBoxW` with `title` and `body` converted to NUL-terminated UTF-16 (a NUL inside
/// either string ends it). Returns 0 when the box could not be shown.
fn message_box(
    owner: Option<HWND>,
    title: &str,
    body: &str,
    style: MESSAGEBOX_STYLE,
) -> MESSAGEBOX_RESULT {
    let title = wide_until_nul(title);
    let body = wide_until_nul(body);
    // SAFETY: both strings are NUL-terminated and outlive the call; the owner, if any, is a
    // window handle (an invalid one only makes the call fail).
    unsafe { MessageBoxW(owner, PCWSTR(body.as_ptr()), PCWSTR(title.as_ptr()), style) }
}

impl Window {
    /// Asks the user to confirm with a modal warning box owned by this window, whose default
    /// button is Cancel. Returns `true` only if the user chose OK (Cancel, Esc, closing the box
    /// or a failure to show it give `false`). A NUL ends each string.
    ///
    /// Blocks until the user answers. Meant to be called from [`crate::App::event`]: the run
    /// loop holds its delivery guard there, so the messages the box's modal loop dispatches to
    /// this window (focus, wakes, resizes, mouse) are only queued, and the app receives them
    /// after `confirm` returns.
    #[must_use]
    pub fn confirm(&self, title: &str, body: &str) -> bool {
        message_box(
            Some(self.raw()),
            title,
            body,
            MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDOK
    }

    /// Informs the user with a modal information box owned by this window. A NUL ends each
    /// string.
    ///
    /// Blocks until the user dismisses it; like [`Window::confirm`], the events its modal loop
    /// produces are queued and delivered after it returns.
    pub fn notify(&self, title: &str, body: &str) {
        let _ = message_box(Some(self.raw()), title, body, MB_OK | MB_ICONINFORMATION);
    }

    fn raw(&self) -> HWND {
        HWND(self.hwnd() as *mut c_void)
    }
}

/// Shows a modal error message box with no owner window (for failures before a window exists or
/// after it is gone). Blocks until the user dismisses it. NULs end each string.
pub fn show_error(caption: &str, text: &str) {
    let _ = message_box(None, caption, text, MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
}

/// Shows a modal information box with no owner window. Blocks until the user dismisses it. NULs
/// end each string.
pub fn show_info(caption: &str, text: &str) {
    let style = MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND;
    let _ = message_box(None, caption, text, style);
}

/// Asks a yes or no question with a modal box with no owner window. `false` also if it could not
/// be shown. Blocks until the user answers. NULs end each string.
#[must_use]
pub fn ask(caption: &str, text: &str) -> bool {
    let style = MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND;
    message_box(None, caption, text, style) == IDYES
}
