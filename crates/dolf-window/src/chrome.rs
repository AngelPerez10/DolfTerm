//! The app-drawn title bar: the regions the app reports and the pure non-client arithmetic the
//! window procedure applies with them (`WM_NCCALCSIZE`, `WM_NCHITTEST`, `WM_SETCURSOR`,
//! `WM_GETMINMAXINFO`).
//!
//! Everything here is in physical client pixels. Nothing calls Win32, so every rule is tested
//! without a window.

use windows::Win32::UI::WindowsAndMessaging::{
    HTCAPTION, HTCLIENT, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, HTTOP, HTTOPLEFT, HTTOPRIGHT,
};

/// Smallest client area of a custom-frame window, in DIP.
pub(crate) const MIN_CLIENT_DIP: (u32, u32) = (640, 400);

/// A rectangle in physical client pixels; it contains `x..x + w` by `y..y + h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RectPx {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl RectPx {
    /// Whether `p` lies inside (the right and bottom edges are outside). An empty or negative
    /// size contains nothing.
    #[must_use]
    pub fn contains(&self, p: (i32, i32)) -> bool {
        let (x, y) = p;
        x >= self.x
            && y >= self.y
            && i64::from(x) < i64::from(self.x) + i64::from(self.w)
            && i64::from(y) < i64::from(self.y) + i64::from(self.h)
    }
}

/// What the app draws in its title bar, in physical client pixels; the window answers
/// `WM_NCHITTEST` and `WM_SETCURSOR` with it. The app sets it on every layout with
/// [`crate::Window::set_chrome_regions`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChromeRegions {
    /// Height of the title bar, from the top of the client area; free space in it drags the
    /// window.
    pub caption_h: i32,
    pub minimize: RectPx,
    pub maximize: RectPx,
    pub close: RectPx,
    /// Controls of the app (tabs, buttons, the sidebar): the app gets their mouse messages.
    pub interactive: Vec<RectPx>,
    /// Where the pointer shows the I-beam (the terminal); `None` shows the arrow everywhere.
    pub text_area: Option<RectPx>,
    /// Text fields outside `text_area`: they show the I-beam too.
    pub text_fields: Vec<RectPx>,
    /// Controls drawn over `text_area`: they show the arrow, except over `text_fields`.
    pub over_text: Vec<RectPx>,
    /// Zones (pane separators) where the pointer shows a resize cursor; they win over
    /// `text_area`.
    pub resize: Vec<(RectPx, ResizeCursor)>,
    /// While a separator is being dragged, the cursor shown over the whole client area.
    pub drag_cursor: Option<ResizeCursor>,
}

/// A resize cursor of a pane separator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeCursor {
    /// Horizontal arrows (`IDC_SIZEWE`): a vertical separator.
    WestEast,
    /// Vertical arrows (`IDC_SIZENS`): a horizontal separator.
    NorthSouth,
}

/// What `WM_SETCURSOR` shows over the client area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CursorKind {
    Resize(ResizeCursor),
    IBeam,
    Arrow,
}

/// The cursor for the client point `p`: the drag cursor, then the resize zones, then the I-beam
/// of the text area, then the arrow. Only `HTCLIENT` gets a say.
#[must_use]
pub(crate) fn cursor_kind(hit: u32, p: (i32, i32), r: &ChromeRegions) -> CursorKind {
    if hit != HTCLIENT {
        return CursorKind::Arrow;
    }
    if let Some(c) = r.drag_cursor {
        return CursorKind::Resize(c);
    }
    // The resize zones win over everything below, `interactive` rects included: a separator's
    // grab zone may overlap a pane's text or a control, and its press goes to the drag.
    if let Some((_, c)) = r.resize.iter().find(|(rect, _)| rect.contains(p)) {
        return CursorKind::Resize(*c);
    }
    if wants_ibeam(hit, p, r) {
        CursorKind::IBeam
    } else {
        CursorKind::Arrow
    }
}

/// A caption button drawn by the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptionButton {
    Minimize,
    Maximize,
    Close,
}

impl CaptionButton {
    /// The button of a non-client hit-test code, if it is one.
    pub(crate) fn from_hit(hit: u32) -> Option<Self> {
        match hit {
            HTMINBUTTON => Some(Self::Minimize),
            HTMAXBUTTON => Some(Self::Maximize),
            HTCLOSE => Some(Self::Close),
            _ => None,
        }
    }
}

/// What `WM_NCCALCSIZE` takes off the window rectangle to get the client area, as
/// (left, top, right, bottom), for a resize frame `frame` pixels thick.
///
/// Restored, the top edge stays in the client area (the app draws the title bar there and
/// [`hit_test`] keeps its top `frame` pixels for resizing). Maximized, the system places the
/// window `frame` pixels past every edge of the monitor, so all four sides are taken off.
#[must_use]
pub(crate) fn client_insets(maximized: bool, frame: i32) -> (i32, i32, i32, i32) {
    let frame = frame.max(0);
    if maximized {
        (frame, frame, frame, frame)
    } else {
        (frame, 0, frame, frame)
    }
}

/// Pixels a maximized window leaves uncovered on each monitor edge that holds an auto-hide
/// taskbar, as Windows Terminal and Chromium do.
pub(crate) const AUTOHIDE_GAP: i32 = 2;

/// What `WM_NCCALCSIZE` of a maximized window also takes off the client area, as (left, top,
/// right, bottom), given which edges of its monitor hold an auto-hide taskbar: [`AUTOHIDE_GAP`]
/// on each of those edges.
///
/// Maximized, [`client_insets`] makes the client area exactly the monitor's work area, and with
/// an auto-hide taskbar the work area is the whole monitor: Windows then treats the window as
/// fullscreen and the taskbar no longer comes up when the pointer reaches that edge. The gap
/// keeps the edge free for it.
#[must_use]
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "one independent flag per monitor edge, in RECT order"
)]
pub(crate) fn autohide_insets(
    left: bool,
    top: bool,
    right: bool,
    bottom: bool,
) -> (i32, i32, i32, i32) {
    let gap = |on: bool| if on { AUTOHIDE_GAP } else { 0 };
    (gap(left), gap(top), gap(right), gap(bottom))
}

/// The hit-test code of the client point `p` in a client area of size `client`, for the
/// regions `r` and a resize frame `frame` pixels thick (S16: only the app's regions and the
/// resize edge produce codes). In order:
///
/// 1. restored, the top `frame` pixels resize (`HTTOP`), with `HTTOPLEFT`/`HTTOPRIGHT` in the
///    `frame`-wide corners;
/// 2. the caption buttons (`HTMINBUTTON`, `HTMAXBUTTON` for Snap Layouts, `HTCLOSE`);
/// 3. the app's controls (`HTCLIENT`);
/// 4. the rest of the title bar drags (`HTCAPTION`);
/// 5. everything else is `HTCLIENT`.
///
/// The side and bottom edges are outside the client area; `DefWindowProcW` answers for them.
#[must_use]
pub(crate) fn hit_test(
    p: (i32, i32),
    client: (i32, i32),
    r: &ChromeRegions,
    frame: i32,
    maximized: bool,
) -> u32 {
    let (x, y) = p;
    if !maximized && (0..frame).contains(&y) {
        return if x < frame {
            HTTOPLEFT
        } else if x >= client.0 - frame {
            HTTOPRIGHT
        } else {
            HTTOP
        };
    }
    if r.minimize.contains(p) {
        return HTMINBUTTON;
    }
    if r.maximize.contains(p) {
        return HTMAXBUTTON;
    }
    if r.close.contains(p) {
        return HTCLOSE;
    }
    if r.interactive.iter().any(|rect| rect.contains(p)) {
        return HTCLIENT;
    }
    if y < r.caption_h {
        return HTCAPTION;
    }
    HTCLIENT
}

/// Whether `WM_SETCURSOR` shows the I-beam: only over the client area (`hit` is `HTCLIENT`)
/// with the client point `p` inside a text field, or inside the text area and not over a control
/// drawn on it.
#[must_use]
pub(crate) fn wants_ibeam(hit: u32, p: (i32, i32), r: &ChromeRegions) -> bool {
    let within = |rects: &[RectPx]| rects.iter().any(|rect| rect.contains(p));
    hit == HTCLIENT
        && (within(&r.text_fields)
            || (r.text_area.is_some_and(|area| area.contains(p)) && !within(&r.over_text)))
}

/// `dip` at `dpi`, rounded to the nearest pixel.
#[must_use]
pub(crate) fn scale(dip: u32, dpi: u32) -> i32 {
    let px = (u64::from(dip) * u64::from(dpi) + 48) / 96;
    i32::try_from(px).unwrap_or(i32::MAX)
}

/// The smallest window size (`ptMinTrackSize`) of a restored custom-frame window: the minimum
/// client area at `dpi` plus the frame taken off by [`client_insets`].
#[must_use]
pub(crate) fn min_track_size(dpi: u32, frame: i32) -> (i32, i32) {
    let (l, t, r, b) = client_insets(false, frame);
    (
        scale(MIN_CLIENT_DIP.0, dpi).saturating_add(l + r),
        scale(MIN_CLIENT_DIP.1, dpi).saturating_add(t + b),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> RectPx {
        RectPx { x, y, w, h }
    }

    /// A 1000 x 600 client area with a 44 px title bar: one tab, and the three buttons at the
    /// right end.
    fn regions() -> ChromeRegions {
        ChromeRegions {
            caption_h: 44,
            minimize: rect(862, 0, 46, 44),
            maximize: rect(908, 0, 46, 44),
            close: rect(954, 0, 46, 44),
            interactive: vec![rect(100, 0, 200, 44)],
            text_area: Some(rect(0, 44, 1000, 556)),
            ..ChromeRegions::default()
        }
    }

    const CLIENT: (i32, i32) = (1000, 600);

    #[test]
    fn restored_client_keeps_top_edge() {
        assert_eq!(client_insets(false, 8), (8, 0, 8, 8));
    }

    #[test]
    fn maximized_client_insets_by_frame() {
        assert_eq!(client_insets(true, 8), (8, 8, 8, 8));
    }

    #[test]
    fn autohide_taskbar_edges_keep_a_gap() {
        assert_eq!(autohide_insets(false, false, false, false), (0, 0, 0, 0));
        assert_eq!(autohide_insets(false, false, false, true), (0, 0, 0, 2));
        assert_eq!(autohide_insets(true, false, false, false), (2, 0, 0, 0));
        assert_eq!(autohide_insets(false, true, false, false), (0, 2, 0, 0));
        assert_eq!(autohide_insets(false, false, true, false), (0, 0, 2, 0));
        assert_eq!(autohide_insets(true, true, true, true), (2, 2, 2, 2));
    }

    #[test]
    fn max_button_hit_test_is_htmaxbutton() {
        let r = regions();
        assert_eq!(hit_test((930, 22), CLIENT, &r, 8, false), HTMAXBUTTON);
        assert_eq!(hit_test((885, 22), CLIENT, &r, 8, false), HTMINBUTTON);
        assert_eq!(hit_test((977, 22), CLIENT, &r, 8, false), HTCLOSE);
        // Maximized there is no top resize edge: the whole button height counts.
        assert_eq!(hit_test((930, 2), CLIENT, &r, 8, true), HTMAXBUTTON);
    }

    #[test]
    fn tab_region_is_client() {
        let r = regions();
        assert_eq!(hit_test((150, 30), CLIENT, &r, 8, false), HTCLIENT);
    }

    #[test]
    fn free_caption_is_htcaption() {
        let r = regions();
        assert_eq!(hit_test((500, 30), CLIENT, &r, 8, false), HTCAPTION);
        assert_eq!(hit_test((500, 43), CLIENT, &r, 8, false), HTCAPTION);
        assert_eq!(hit_test((500, 44), CLIENT, &r, 8, false), HTCLIENT);
    }

    #[test]
    fn top_edge_resizes_only_when_restored() {
        let r = regions();
        assert_eq!(hit_test((500, 2), CLIENT, &r, 8, false), HTTOP);
        assert_eq!(hit_test((3, 2), CLIENT, &r, 8, false), HTTOPLEFT);
        assert_eq!(hit_test((995, 2), CLIENT, &r, 8, false), HTTOPRIGHT);
        // The edge wins over a control or button under it.
        assert_eq!(hit_test((150, 2), CLIENT, &r, 8, false), HTTOP);
        assert_ne!(hit_test((500, 2), CLIENT, &r, 8, true), HTTOP);
        assert_eq!(hit_test((500, 2), CLIENT, &r, 8, true), HTCAPTION);
        assert_eq!(hit_test((995, 2), CLIENT, &r, 8, true), HTCLOSE);
    }

    #[test]
    fn without_regions_everything_is_client() {
        let r = ChromeRegions::default();
        assert_eq!(hit_test((500, 20), CLIENT, &r, 8, true), HTCLIENT);
        assert_eq!(hit_test((500, 20), CLIENT, &r, 8, false), HTCLIENT);
    }

    #[test]
    fn rect_contains_is_half_open_and_overflow_safe() {
        let r = rect(10, 20, 5, 5);
        assert!(r.contains((10, 20)) && r.contains((14, 24)));
        assert!(!r.contains((15, 20)) && !r.contains((10, 25)) && !r.contains((9, 20)));
        assert!(!rect(0, 0, 0, 10).contains((0, 0)));
        assert!(!rect(0, 0, -5, 10).contains((0, 0)));
        let huge = rect(i32::MAX - 1, 0, i32::MAX, 1);
        assert!(huge.contains((i32::MAX, 0)));
    }

    #[test]
    fn ibeam_only_over_the_text_area() {
        let r = regions();
        assert!(wants_ibeam(HTCLIENT, (500, 300), &r));
        assert!(
            !wants_ibeam(HTCLIENT, (150, 30), &r),
            "a tab shows the arrow"
        );
        assert!(!wants_ibeam(HTCAPTION, (500, 300), &r));
        assert!(!wants_ibeam(
            HTCLIENT,
            (500, 300),
            &ChromeRegions::default()
        ));
    }

    #[test]
    fn fields_show_the_ibeam_and_controls_over_the_text_the_arrow() {
        let mut r = regions();
        r.over_text = vec![rect(600, 50, 380, 36)];
        r.text_fields = vec![rect(610, 54, 200, 28), rect(10, 100, 50, 30)];
        assert!(wants_ibeam(HTCLIENT, (700, 60), &r), "the bar's field");
        assert!(!wants_ibeam(HTCLIENT, (900, 60), &r), "the bar's buttons");
        assert!(wants_ibeam(HTCLIENT, (500, 60), &r), "the terminal");
        r.text_area = None;
        assert!(
            wants_ibeam(HTCLIENT, (20, 110), &r),
            "a field without a terminal"
        );
        assert!(!wants_ibeam(HTCLIENT, (500, 60), &r));
        assert!(!wants_ibeam(HTCAPTION, (20, 110), &r));
    }

    #[test]
    fn cursor_priority_is_drag_then_resize_then_ibeam_then_arrow() {
        let mut r = regions();
        r.resize = vec![(rect(100, 50, 6, 350), ResizeCursor::WestEast)];
        let in_zone = (102, 100);
        let text = (500, 300);
        assert_eq!(
            cursor_kind(HTCLIENT, in_zone, &r),
            CursorKind::Resize(ResizeCursor::WestEast)
        );
        assert_eq!(cursor_kind(HTCLIENT, text, &r), CursorKind::IBeam);
        assert_eq!(cursor_kind(HTCLIENT, (150, 30), &r), CursorKind::Arrow);
        assert_eq!(cursor_kind(HTCAPTION, in_zone, &r), CursorKind::Arrow);
        r.drag_cursor = Some(ResizeCursor::NorthSouth);
        let ns = CursorKind::Resize(ResizeCursor::NorthSouth);
        assert_eq!(cursor_kind(HTCLIENT, in_zone, &r), ns);
        assert_eq!(cursor_kind(HTCLIENT, text, &r), ns);
        assert_eq!(cursor_kind(HTCLIENT, (150, 30), &r), ns);
    }

    #[test]
    fn caption_buttons_map_from_hit_codes() {
        assert_eq!(
            CaptionButton::from_hit(HTMINBUTTON),
            Some(CaptionButton::Minimize)
        );
        assert_eq!(
            CaptionButton::from_hit(HTMAXBUTTON),
            Some(CaptionButton::Maximize)
        );
        assert_eq!(CaptionButton::from_hit(HTCLOSE), Some(CaptionButton::Close));
        assert_eq!(CaptionButton::from_hit(HTCAPTION), None);
        assert_eq!(CaptionButton::from_hit(HTCLIENT), None);
    }

    #[test]
    fn min_track_size_scales_and_adds_the_frame() {
        assert_eq!(min_track_size(96, 8), (640 + 16, 400 + 8));
        assert_eq!(min_track_size(144, 11), (960 + 22, 600 + 11));
    }
}
