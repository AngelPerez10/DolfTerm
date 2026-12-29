//! Where things are in the window, and posting the mouse there.

use std::thread;
use std::time::{Duration, Instant};

use dolf_render::RectF;
use dolf_ui::ChromeLayout;
use dolf_ui::chrome::theme::PANE_HEADER_H;

use super::Dolfterm;
use dolf_uiprobe as ui_probe;

pub(crate) const WM_LBUTTONDOWN: u32 = 0x0201;
pub(crate) const WM_LBUTTONUP: u32 = 0x0202;
pub(crate) const WM_RBUTTONDOWN: u32 = 0x0204;
pub(crate) const WM_RBUTTONUP: u32 = 0x0205;
pub(crate) const WM_MOUSEWHEEL: u32 = 0x020A;
pub(crate) const WM_MOUSEMOVE: u32 = 0x0200;
pub(crate) const MK_LBUTTON: usize = 0x0001;
const MK_RBUTTON: usize = 0x0002;

/// Pixels per DIP of `hwnd`.
pub(crate) fn scale(hwnd: isize) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let dpi = ui_probe::window_dpi(hwnd) as f32;
    dpi / 96.0
}

/// `v` rounded to a whole pixel.
pub(crate) fn px(v: f32) -> i32 {
    #[allow(clippy::cast_possible_truncation)]
    let p = v.round() as i32;
    p
}

/// The content of the only pane of a tab, under its header.
pub(crate) fn content(layout: &ChromeLayout) -> RectF {
    RectF {
        y: layout.pane.y + PANE_HEADER_H,
        h: layout.pane.h - PANE_HEADER_H,
        ..layout.pane
    }
}

/// The header of the only pane of a tab.
pub(crate) fn header(layout: &ChromeLayout) -> RectF {
    RectF {
        h: PANE_HEADER_H,
        ..layout.pane
    }
}

impl Dolfterm {
    /// A point (physical client pixels) a few pixels inside the first cell of the first row,
    /// with the sidebar open (as the app starts): the pane origin of the chrome layout plus the
    /// padding of 10 DIP, at the window's DPI.
    pub(crate) fn first_cell(hwnd: isize) -> (i32, i32) {
        Self::first_cell_with(hwnd, true)
    }

    /// [`Dolfterm::first_cell`] with the sidebar open or closed.
    pub(crate) fn first_cell_with(hwnd: isize, sidebar_open: bool) -> (i32, i32) {
        let scale = scale(hwnd);
        // The pane origin does not depend on the client size or the tab count.
        let pane = content(&ChromeLayout::compute((1280.0, 800.0), 1, sidebar_open));
        let pad = 10.0 * scale;
        let x = (pane.x * scale).round() + pad;
        let y = (pane.y * scale).round() + pad;
        (px(x) + 3, px(y) + 3)
    }

    /// The chrome layout of the window now, for `tabs` tabs, and its scale (pixels per DIP).
    pub(crate) fn chrome(&self, hwnd: isize, tabs: usize, sidebar_open: bool) -> ChromeLayout {
        let scale = scale(hwnd);
        let capture = ui_probe::capture_client(hwnd, self.pid).unwrap();
        #[allow(clippy::cast_precision_loss)]
        let client = (capture.width as f32 / scale, capture.height as f32 / scale);
        ChromeLayout::compute(client, tabs, sidebar_open)
    }

    /// The client pixel at the centre of the DIP rectangle `r`.
    pub(crate) fn center_px(hwnd: isize, r: RectF) -> (i32, i32) {
        let scale = scale(hwnd);
        (px((r.x + r.w / 2.0) * scale), px((r.y + r.h / 2.0) * scale))
    }

    /// Posts a left click (press and release) at `at`.
    pub(crate) fn left_click(&self, hwnd: isize, at: (i32, i32)) {
        ui_probe::post_mouse(hwnd, self.pid, WM_LBUTTONDOWN, MK_LBUTTON, at.0, at.1).unwrap();
        ui_probe::post_mouse(hwnd, self.pid, WM_LBUTTONUP, 0, at.0, at.1).unwrap();
    }

    /// Posts a left click on the chrome at `at`. The app acts on chrome clicks only while it
    /// believes it has the focus (security rule S20), so the click is preceded by the
    /// `WM_SETFOCUS` a real activation delivers; the post does not take the system focus.
    pub(crate) fn chrome_click(&self, hwnd: isize, at: (i32, i32)) {
        ui_probe::post_focus(hwnd, self.pid).unwrap();
        self.left_click(hwnd, at);
    }

    /// Posts a right click (press and release) at `at`. The app copies or pastes on a right
    /// click only while it believes it has the focus (security rule S11), so the click is
    /// preceded by the `WM_SETFOCUS` a real activation delivers. The post does not take the
    /// system focus from the user's window.
    pub(crate) fn right_click(&self, hwnd: isize, at: (i32, i32)) {
        ui_probe::post_focus(hwnd, self.pid).unwrap();
        ui_probe::post_mouse(hwnd, self.pid, WM_RBUTTONDOWN, MK_RBUTTON, at.0, at.1).unwrap();
        ui_probe::post_mouse(hwnd, self.pid, WM_RBUTTONUP, 0, at.0, at.1).unwrap();
    }

    /// Posts one wheel message of `delta` (120 per notch, positive is up) over the first cell
    /// (the app scrolls only for a wheel over the terminal pane); the message carries the point
    /// in screen coordinates.
    pub(crate) fn wheel(&self, hwnd: isize, delta: i16) {
        let wparam = usize::from(delta.cast_unsigned()) << 16;
        let (x, y) = ui_probe::client_to_screen(hwnd, self.pid, Self::first_cell(hwnd)).unwrap();
        ui_probe::post_mouse(hwnd, self.pid, WM_MOUSEWHEEL, wparam, x, y).unwrap();
    }

    /// Posts one wheel message of `delta` over the client point `at` (the message carries the
    /// point in screen coordinates).
    pub(crate) fn wheel_at(&self, hwnd: isize, at: (i32, i32), delta: i16) {
        let wparam = usize::from(delta.cast_unsigned()) << 16;
        let (x, y) = ui_probe::client_to_screen(hwnd, self.pid, at).unwrap();
        ui_probe::post_mouse(hwnd, self.pid, WM_MOUSEWHEEL, wparam, x, y).unwrap();
    }

    /// Posts a pointer move to the client point `at`, with `buttons` (`MK_*`) held.
    pub(crate) fn mouse_move(&self, hwnd: isize, at: (i32, i32), buttons: usize) {
        ui_probe::post_mouse(hwnd, self.pid, WM_MOUSEMOVE, buttons, at.0, at.1).unwrap();
    }

    /// Posts a left press at `at`.
    pub(crate) fn left_down(&self, hwnd: isize, at: (i32, i32)) {
        ui_probe::post_mouse(hwnd, self.pid, WM_LBUTTONDOWN, MK_LBUTTON, at.0, at.1).unwrap();
    }

    /// Posts a left release at `at`.
    pub(crate) fn left_up(&self, hwnd: isize, at: (i32, i32)) {
        ui_probe::post_mouse(hwnd, self.pid, WM_LBUTTONUP, 0, at.0, at.1).unwrap();
    }

    /// Waits up to `timeout` for a capture that stays identical for `quiet`; returns it.
    pub(crate) fn wait_stable_capture(
        &self,
        hwnd: isize,
        quiet: Duration,
        timeout: Duration,
    ) -> Option<ui_probe::Capture> {
        let deadline = Instant::now() + timeout;
        let mut last = ui_probe::capture_client(hwnd, self.pid).ok()?;
        let mut since = Instant::now();
        loop {
            thread::sleep(Duration::from_millis(50));
            let now = ui_probe::capture_client(hwnd, self.pid).ok()?;
            if now == last {
                if since.elapsed() >= quiet {
                    return Some(now);
                }
            } else {
                last = now;
                since = Instant::now();
            }
            if Instant::now() >= deadline {
                return None;
            }
        }
    }

    /// The capture once it differs from `before`, within `timeout`.
    pub(crate) fn wait_capture_other_than(
        &self,
        hwnd: isize,
        before: &ui_probe::Capture,
        timeout: Duration,
    ) -> Option<ui_probe::Capture> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(now) = ui_probe::capture_client(hwnd, self.pid)
                && now != *before
            {
                return Some(now);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}
