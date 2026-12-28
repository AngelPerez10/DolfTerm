//! The custom frame: hit tests, caption buttons and maximizing.

use dolf_window::{CaptionButton, WindowEvent};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetWindowLongPtrW, GetWindowRect, IsIconic, SIZE_MINIMIZED, SIZE_RESTORED,
    SendMessageW, SetWindowLongPtrW, WM_CAPTURECHANGED, WM_DPICHANGED, WM_KILLFOCUS, WM_SIZE,
};

use super::chrome::{
    CHROME_DIP, HTCAPTION, HTCLOSE, HTLEFT, HTMAXBUTTON, HTMINBUTTON, HTTOP, WM_NCLBUTTONDOWN,
    WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, caption_events, center, chrome_window,
    frame_px, min_track, nc_calc, nc_hit, px, test_regions,
};
use super::mouse::HTCLIENT;
use super::support::{assert_owned, hidden_window, post, record, record_in, send};

const SIZE_MAXIMIZED: usize = 2;

#[test]
fn custom_frame_client_is_the_requested_size() {
    let window = chrome_window();
    let dpi = window.dpi();
    assert_eq!(
        window.client_size_px(),
        (
            u32::try_from(px(CHROME_DIP.0, dpi)).unwrap(),
            u32::try_from(px(CHROME_DIP.1, dpi)).unwrap()
        )
    );
    assert!(!window.is_maximized());
}

#[test]
fn nccalcsize_keeps_the_top_edge_while_restored() {
    let window = chrome_window();
    let f = frame_px(window.dpi());
    let proposed = RECT {
        left: 100,
        top: 50,
        right: 1100,
        bottom: 850,
    };
    assert_eq!(
        nc_calc(&window, proposed),
        RECT {
            left: 100 + f,
            top: 50,
            right: 1100 - f,
            bottom: 850 - f,
        }
    );
}

#[test]
fn nchittest_uses_the_regions() {
    let window = chrome_window();
    let (w, _) = window.client_size_px();
    let w = i32::try_from(w).unwrap();
    let regions = test_regions(w);
    window.set_chrome_regions(regions.clone());
    let f = frame_px(window.dpi());
    assert_eq!(
        nc_hit(&window, center(regions.maximize)),
        HTMAXBUTTON.cast_signed()
    );
    assert_eq!(
        nc_hit(&window, center(regions.minimize)),
        HTMINBUTTON.cast_signed()
    );
    assert_eq!(
        nc_hit(&window, center(regions.close)),
        HTCLOSE.cast_signed()
    );
    assert_eq!(nc_hit(&window, (150, 20)), HTCLIENT, "a tab is client");
    assert_eq!(
        nc_hit(&window, (500, 20)),
        HTCAPTION.cast_signed(),
        "free title bar drags"
    );
    assert_eq!(nc_hit(&window, (500, 200)), HTCLIENT, "the terminal");
    assert_eq!(nc_hit(&window, (500, f / 2)), HTTOP, "top resize edge");
    // Left of the client area is the system's resize frame.
    assert_eq!(nc_hit(&window, (-f / 2, 200)), HTLEFT);

    // Without the custom frame the same point is the plain client area.
    let plain = hidden_window();
    plain.set_chrome_regions(regions.clone());
    assert_eq!(nc_hit(&plain, (300, 20)), HTCLIENT);
}

#[test]
fn caption_minimize_click_minimizes() {
    let mut iconic = false;
    let events = record_in(chrome_window(), |w| {
        send(w.hwnd(), WM_NCLBUTTONDOWN, HTMINBUTTON, 0);
        send(w.hwnd(), WM_NCLBUTTONUP, HTMINBUTTON, 0);
        // SAFETY: plain query on a window of this thread.
        iconic = unsafe { IsIconic(HWND(w.hwnd() as *mut _)) }.as_bool();
    });
    assert!(iconic, "the window is minimized");
    assert_eq!(
        caption_events(&events),
        [
            WindowEvent::CaptionPressed(Some(CaptionButton::Minimize)),
            WindowEvent::Minimized,
            WindowEvent::CaptionPressed(None),
        ]
    );
}

#[test]
fn forged_caption_button_up_without_down_is_ignored() {
    let events = record_in(chrome_window(), |w| {
        // A release with no press at all.
        post(w.hwnd(), WM_NCLBUTTONUP, HTCLOSE, 0);
        // A press on another button released over Close.
        post(w.hwnd(), WM_NCLBUTTONDOWN, HTMINBUTTON, 0);
        post(w.hwnd(), WM_NCLBUTTONUP, HTCLOSE, 0);
        // A press on Close that left the non-client area before its release.
        post(w.hwnd(), WM_NCLBUTTONDOWN, HTCLOSE, 0);
        post(w.hwnd(), WM_NCMOUSELEAVE, 0, 0);
        post(w.hwnd(), WM_NCLBUTTONUP, HTCLOSE, 0);
    });
    assert!(!events.contains(&WindowEvent::CloseRequested), "{events:?}");
    assert!(!events.contains(&WindowEvent::Minimized), "{events:?}");
}

#[test]
fn caption_close_click_requests_close() {
    let events = record_in(chrome_window(), |w| {
        post(w.hwnd(), WM_NCLBUTTONDOWN, HTCLOSE, 0);
        post(w.hwnd(), WM_NCLBUTTONUP, HTCLOSE, 0);
    });
    assert_eq!(
        caption_events(&events),
        [
            WindowEvent::CaptionPressed(Some(CaptionButton::Close)),
            WindowEvent::CloseRequested,
            WindowEvent::CaptionPressed(None),
        ]
    );
}

#[test]
fn caption_hover_events_only_on_change() {
    let events = record_in(chrome_window(), |w| {
        post(w.hwnd(), WM_NCMOUSEMOVE, HTMAXBUTTON, 0);
        post(w.hwnd(), WM_NCMOUSEMOVE, HTMAXBUTTON, 0);
        post(w.hwnd(), WM_NCMOUSEMOVE, HTCLOSE, 0);
        post(w.hwnd(), WM_NCMOUSEMOVE, HTCAPTION, 0);
        post(w.hwnd(), WM_NCMOUSEMOVE, HTCAPTION, 0);
        post(w.hwnd(), WM_NCMOUSEMOVE, HTMINBUTTON, 0);
        post(w.hwnd(), WM_NCMOUSELEAVE, 0, 0);
        post(w.hwnd(), WM_NCMOUSELEAVE, 0, 0);
    });
    assert_eq!(
        caption_events(&events),
        [
            WindowEvent::CaptionHover(Some(CaptionButton::Maximize)),
            WindowEvent::CaptionHover(Some(CaptionButton::Close)),
            WindowEvent::CaptionHover(None),
            WindowEvent::CaptionHover(Some(CaptionButton::Minimize)),
            WindowEvent::CaptionHover(None),
        ]
    );
}

/// Sets or clears `WS_MAXIMIZE` on a window of this thread, the bit `IsZoomed` reads, without
/// showing, moving or activating it.
fn set_zoomed_style(hwnd: isize, zoomed: bool) {
    const WS_MAXIMIZE: isize = 0x0100_0000;
    assert_owned(hwnd);
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: plain query and update of the style of a window of this thread.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let style = if zoomed {
            style | WS_MAXIMIZE
        } else {
            style & !WS_MAXIMIZE
        };
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
    }
}

#[test]
fn maximized_is_reported_on_change() {
    let size = 0x12C | (0xC8 << 16);
    let events = record_in(chrome_window(), |w| {
        // The zoom state comes from the window: maximizing a hidden window would show and
        // activate it, so the test sets the style bit IsZoomed reads instead.
        set_zoomed_style(w.hwnd(), true);
        send(w.hwnd(), WM_SIZE, SIZE_MAXIMIZED, size);
        send(w.hwnd(), WM_SIZE, SIZE_MAXIMIZED, size);
        // A minimize keeps the state.
        send(w.hwnd(), WM_SIZE, SIZE_MINIMIZED as usize, 0);
        set_zoomed_style(w.hwnd(), false);
        send(w.hwnd(), WM_SIZE, SIZE_RESTORED as usize, size);
    });
    assert_eq!(
        caption_events(&events),
        [
            WindowEvent::Maximized(true),
            WindowEvent::Minimized,
            WindowEvent::Maximized(false)
        ]
    );
    // Without the custom frame nothing new is reported.
    let events = record(|w| post(w.hwnd(), WM_SIZE, SIZE_MAXIMIZED, size));
    assert!(caption_events(&events).is_empty(), "{events:?}");
}

#[test]
fn forged_maximized_size_is_not_a_maximize() {
    // The window is not zoomed: a WM_SIZE that says SIZE_MAXIMIZED reports no maximize.
    let size = 0x12C | (0xC8 << 16);
    let events = record_in(chrome_window(), |w| {
        post(w.hwnd(), WM_SIZE, SIZE_MAXIMIZED, size);
        post(w.hwnd(), WM_SIZE, SIZE_RESTORED as usize, size);
    });
    assert!(caption_events(&events).is_empty(), "{events:?}");
}

#[test]
fn focus_or_capture_loss_ends_a_caption_press() {
    let events = record_in(chrome_window(), |w| {
        post(w.hwnd(), WM_NCLBUTTONDOWN, HTCLOSE, 0);
        post(w.hwnd(), WM_KILLFOCUS, 0, 0);
        post(w.hwnd(), WM_NCLBUTTONUP, HTCLOSE, 0);
        post(w.hwnd(), WM_NCLBUTTONDOWN, HTMINBUTTON, 0);
        post(w.hwnd(), WM_CAPTURECHANGED, 0, 0);
        post(w.hwnd(), WM_NCLBUTTONUP, HTMINBUTTON, 0);
    });
    assert_eq!(
        caption_events(&events),
        [
            WindowEvent::CaptionPressed(Some(CaptionButton::Close)),
            WindowEvent::CaptionPressed(None),
            WindowEvent::CaptionPressed(Some(CaptionButton::Minimize)),
            WindowEvent::CaptionPressed(None),
        ]
    );
}

#[test]
fn dpi_change_rescales_regions() {
    let mut before = None;
    let mut after = None;
    let mut target = 0;
    record_in(chrome_window(), |w| {
        let dpi = w.dpi();
        let proposed = RECT {
            left: 0,
            top: 0,
            right: 2000,
            bottom: 1500,
        };
        before = Some((dpi, nc_calc(w, proposed), min_track(w)));
        target = if dpi == 144 { 192 } else { 144 };
        let mut rect = RECT::default();
        // SAFETY: valid window owned by this thread and a valid out pointer.
        unsafe { GetWindowRect(HWND(w.hwnd() as *mut _), &raw mut rect) }.unwrap();
        assert_owned(w.hwnd());
        // SAFETY: the window belongs to this thread; lParam points to a live RECT.
        unsafe {
            SendMessageW(
                HWND(w.hwnd() as *mut _),
                WM_DPICHANGED,
                Some(WPARAM(target | (target << 16))),
                Some(LPARAM(std::ptr::from_ref(&rect) as isize)),
            );
        }
        after = Some((nc_calc(w, proposed), min_track(w)));
    });
    let (dpi, calc, min) = before.unwrap();
    let f = frame_px(dpi);
    assert_eq!(
        (calc.left, calc.top, 2000 - calc.right, 1500 - calc.bottom),
        (f, 0, f, f)
    );
    assert_eq!(min, (px(640, dpi) + 2 * f, px(400, dpi) + f));
    let target = u32::try_from(target).unwrap();
    let (calc, min) = after.unwrap();
    let f = frame_px(target);
    assert_ne!(f, frame_px(dpi), "the frame differs between the two DPIs");
    assert_eq!(
        (calc.left, calc.top, 2000 - calc.right, 1500 - calc.bottom),
        (f, 0, f, f)
    );
    assert_eq!(min, (px(640, target) + 2 * f, px(400, target) + f));
}
