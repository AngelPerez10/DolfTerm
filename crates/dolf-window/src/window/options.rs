//! What a window is created with, and why it can fail.

use windows::Win32::Foundation::GetLastError;
use windows::Win32::UI::WindowsAndMessaging::{SHOW_WINDOW_CMD, SW_SHOW, SW_SHOWNOACTIVATE};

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

/// How a window is shown when it is created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    Hidden,
    /// In front and with the focus.
    Active,
    /// Without taking the focus from the window that has it.
    Inactive,
}

impl Show {
    pub(super) fn command(self) -> Option<SHOW_WINDOW_CMD> {
        match self {
            Show::Hidden => None,
            Show::Active => Some(SW_SHOW),
            Show::Inactive => Some(SW_SHOWNOACTIVATE),
        }
    }
}

/// How to create a [`Window`].
#[derive(Debug, Clone)]
pub struct WindowOptions {
    pub title: String,
    /// Client-area size in DIP; scaled by the DPI of the monitor the window opens on.
    pub client_dip: (u32, u32),
    pub show: Show,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests of the app rely on it: the user goes on typing in another window meanwhile.
    #[test]
    fn only_an_active_window_takes_the_focus() {
        assert_eq!(Show::Hidden.command(), None);
        assert_eq!(Show::Active.command(), Some(SW_SHOW));
        assert_eq!(Show::Inactive.command(), Some(SW_SHOWNOACTIVATE));
    }
}
