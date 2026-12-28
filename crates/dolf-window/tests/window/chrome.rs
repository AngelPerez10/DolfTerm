//! Windows with the custom frame, and their messages.

use dolf_window::{ChromeRegions, RectPx, Window, WindowEvent, WindowOptions};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::WindowsAndMessaging::{
    MINMAXINFO, NCCALCSIZE_PARAMS, SM_CXFRAME, SM_CXPADDEDBORDER, SendMessageW,
};

use super::support::{assert_owned, point_lparam, send};

// --- Custom title bar (milestone 3.3a, S16) -------------------------------------------------

pub(super) const WM_NCCALCSIZE: u32 = 0x0083;

const WM_NCHITTEST: u32 = 0x0084;

pub(super) const WM_NCMOUSEMOVE: u32 = 0x00A0;

pub(super) const WM_NCLBUTTONDOWN: u32 = 0x00A1;

pub(super) const WM_NCLBUTTONUP: u32 = 0x00A2;

pub(super) const WM_NCMOUSELEAVE: u32 = 0x02A2;

pub(super) const WM_GETMINMAXINFO: u32 = 0x0024;

pub(super) const WM_GETICON: u32 = 0x007F;

pub(super) const HTCAPTION: usize = 2;

pub(super) const HTLEFT: isize = 10;

pub(super) const HTTOP: isize = 12;

pub(super) const HTMINBUTTON: usize = 8;

pub(super) const HTMAXBUTTON: usize = 9;

pub(super) const HTCLOSE: usize = 20;

pub(super) const ICON_SMALL: usize = 0;

pub(super) const ICON_BIG: usize = 1;

/// Client size of the custom-frame test windows, in DIP (above the 640 x 400 minimum).
pub(super) const CHROME_DIP: (u32, u32) = (800, 500);

pub(super) fn chrome_options() -> WindowOptions {
    WindowOptions {
        title: "dolf-window chrome test".into(),
        client_dip: CHROME_DIP,
        visible: false,
        custom_frame: true,
        icon_resource: None,
        test_commands: false,
    }
}

pub(super) fn chrome_window() -> Window {
    Window::create(&chrome_options()).expect("create window")
}

pub(super) fn px(dip: u32, dpi: u32) -> i32 {
    i32::try_from((dip * dpi + 48) / 96).unwrap()
}

/// The resize frame thickness at `dpi`, as the window computes it.
pub(super) fn frame_px(dpi: u32) -> i32 {
    // SAFETY: plain queries.
    unsafe {
        GetSystemMetricsForDpi(SM_CXFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// Title-bar regions for a client area `w` pixels wide: 40 px high, one tab at x 100..300 and
/// the three 46 px buttons at the right end, with the terminal below.
pub(super) fn test_regions(w: i32) -> ChromeRegions {
    let button = |i: i32| RectPx {
        x: w - 46 * (3 - i),
        y: 0,
        w: 46,
        h: 40,
    };
    ChromeRegions {
        caption_h: 40,
        minimize: button(0),
        maximize: button(1),
        close: button(2),
        interactive: vec![RectPx {
            x: 100,
            y: 0,
            w: 200,
            h: 40,
        }],
        text_area: Some(RectPx {
            x: 0,
            y: 40,
            w,
            h: 400,
        }),
        ..ChromeRegions::default()
    }
}

pub(super) fn center(r: RectPx) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

/// `WM_NCHITTEST` at the client point `p`, sent with screen coordinates as the system does.
pub(super) fn nc_hit(window: &Window, p: (i32, i32)) -> isize {
    let mut point = POINT { x: p.0, y: p.1 };
    // SAFETY: a window of this thread and a valid in/out pointer.
    assert!(unsafe { ClientToScreen(HWND(window.hwnd() as *mut _), &raw mut point) }.as_bool());
    send(
        window.hwnd(),
        WM_NCHITTEST,
        0,
        point_lparam(point.x, point.y),
    )
}

/// The client rectangle `WM_NCCALCSIZE` makes of the window rectangle `proposed`.
pub(super) fn nc_calc(window: &Window, proposed: RECT) -> RECT {
    let mut params = NCCALCSIZE_PARAMS {
        rgrc: [proposed; 3],
        lppos: std::ptr::null_mut(),
    };
    assert_owned(window.hwnd());
    // SAFETY: a window of this thread, sent synchronously; lParam points to a live
    // NCCALCSIZE_PARAMS for the whole call.
    let r = unsafe {
        SendMessageW(
            HWND(window.hwnd() as *mut _),
            WM_NCCALCSIZE,
            Some(WPARAM(1)),
            Some(LPARAM(std::ptr::from_mut(&mut params) as isize)),
        )
    };
    assert_eq!(r.0, 0, "the proposed rectangle becomes the client area");
    params.rgrc[0]
}

/// The `ptMinTrackSize` the window reports.
pub(super) fn min_track(window: &Window) -> (i32, i32) {
    let mut info = MINMAXINFO::default();
    assert_owned(window.hwnd());
    // SAFETY: a window of this thread, sent synchronously; lParam points to a live MINMAXINFO.
    unsafe {
        SendMessageW(
            HWND(window.hwnd() as *mut _),
            WM_GETMINMAXINFO,
            Some(WPARAM(0)),
            Some(LPARAM(std::ptr::from_mut(&mut info) as isize)),
        );
    }
    (info.ptMinTrackSize.x, info.ptMinTrackSize.y)
}

pub(super) fn caption_events(events: &[WindowEvent]) -> Vec<WindowEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                WindowEvent::CaptionHover(_)
                    | WindowEvent::CaptionPressed(_)
                    | WindowEvent::CloseRequested
                    | WindowEvent::Minimized
                    | WindowEvent::Maximized(_)
            )
        })
        .cloned()
        .collect()
}
