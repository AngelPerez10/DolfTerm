//! Where every element of the chrome goes, which one is under a point, and the regions the
//! window hit-tests with.
//!
//! Layout of the title bar, left to right (DIPs, see `theme`):
//!
//! - the sidebar button, a 32 DIP square at x 12 (centred in the 44 DIP bar);
//! - with the sidebar open, the `DolfTerm` label at x 52 and a separator at `SIDEBAR_W`; the
//!   tabs start after it, at `SIDEBAR_W + 1`. With the sidebar closed they start at x 52;
//! - the tabs, each followed by a 1 DIP separator, then the new-tab button;
//! - free space (it drags the window), then the three right icons, 8 DIP of free space, and the
//!   three caption buttons against the right edge.

use dolf_render::RectF;
use dolf_window::{CaptionButton, ChromeRegions, RectPx};

use super::sidebar::{self, SidebarParts};
use super::theme::{
    AFTER_TOGGLE_X, CAPTION_BTN_W, PLUS_W, RIGHT_GAP, RIGHT_ICON, RIGHT_ICON_STRIDE, SEPARATOR_W,
    SIDEBAR_TOGGLE_X, SIDEBAR_W, TAB_CLOSE, TAB_CLOSE_PAD, TAB_MAX_W, TAB_MIN_W, TITLE_BAR_H,
};
use super::{ChromeHit, ChromeState};

/// The caption buttons, left to right, as in [`ChromeLayout::caption`].
const CAPTION_BUTTONS: [CaptionButton; 3] = [
    CaptionButton::Minimize,
    CaptionButton::Maximize,
    CaptionButton::Close,
];

/// The right icons, left to right, as in [`ChromeLayout::right_icons`].
const RIGHT_ICONS: [ChromeHit; 3] = [ChromeHit::Usage, ChromeHit::Activity, ChromeHit::Globe];

/// The chrome placed in a client area, in DIPs.
///
/// `tabs` and `tab_close` hold one rectangle per visible *slot*, not per tab: when the tabs do
/// not fit at [`TAB_MIN_W`], only the first slots are shown, and an active tab past them takes
/// the last slot. [`ChromeLayout::tab_in_slot`] and [`ChromeLayout::slot_of`] map between the
/// two.
///
/// Each tab slot owns the 1 DIP separator after it for hit testing and for the window regions,
/// so there is no draggable gap between two tabs.
#[derive(Debug, Clone, PartialEq)]
pub struct ChromeLayout {
    /// The whole client area, at the origin.
    pub client: RectF,
    pub title_bar: RectF,
    /// The sidebar below the title bar, when it is open.
    pub sidebar: Option<RectF>,
    /// The New session button, the folder button, the list area and the other fixed parts of
    /// the sidebar, when it is open. The rows depend on the sessions, so they are placed when
    /// hit testing and drawing (see [`sidebar`]).
    pub sidebar_parts: Option<SidebarParts>,
    /// Everything below the title bar and right of the sidebar: where the terminal goes.
    pub pane: RectF,
    /// The visible tab slots.
    pub tabs: Vec<RectF>,
    /// The close square of each visible tab slot.
    pub tab_close: Vec<RectF>,
    pub new_tab: RectF,
    /// Usage, activity and globe.
    pub right_icons: [RectF; 3],
    /// Minimise, maximise and close.
    pub caption: [RectF; 3],
    pub sidebar_toggle: RectF,
    /// The number of tabs the layout was computed for (visible or not).
    pub tab_count: usize,
}

impl ChromeLayout {
    /// Places the chrome in a client area of `client_dip` with `tab_count` tabs. Sizes that are
    /// negative or not finite count as zero.
    #[must_use]
    pub fn compute(client_dip: (f32, f32), tab_count: usize, sidebar_open: bool) -> ChromeLayout {
        let w = dim(client_dip.0);
        let h = dim(client_dip.1);
        let bar = |x: f32, width: f32| RectF {
            x,
            y: 0.0,
            w: width,
            h: TITLE_BAR_H,
        };
        let icon = |x: f32| RectF {
            x,
            y: (TITLE_BAR_H - RIGHT_ICON) / 2.0,
            w: RIGHT_ICON,
            h: RIGHT_ICON,
        };

        let caption = [3.0, 2.0, 1.0].map(|k| bar(w - k * CAPTION_BTN_W, CAPTION_BTN_W));
        let globe_x = caption[0].x - RIGHT_GAP - RIGHT_ICON;
        let right_icons = [2.0, 1.0, 0.0].map(|k| icon(globe_x - k * RIGHT_ICON_STRIDE));

        let tabs_x = if sidebar_open {
            SIDEBAR_W + SEPARATOR_W
        } else {
            AFTER_TOGGLE_X
        };
        let tabs_end = right_icons[0].x - RIGHT_GAP - PLUS_W;
        let (slots, tab_w) = fit_tabs((tabs_end - tabs_x).max(0.0), tab_count);
        let stride = tab_w + SEPARATOR_W;
        #[allow(clippy::cast_precision_loss)]
        let slot_x = |i: usize| tabs_x + i as f32 * stride;
        let tabs: Vec<RectF> = (0..slots).map(|i| bar(slot_x(i), tab_w)).collect();
        let tab_close = tabs
            .iter()
            .map(|t| RectF {
                x: t.x + t.w - TAB_CLOSE_PAD - TAB_CLOSE,
                y: (TITLE_BAR_H - TAB_CLOSE) / 2.0,
                w: TAB_CLOSE,
                h: TAB_CLOSE,
            })
            .collect();

        let body_h = (h - TITLE_BAR_H).max(0.0);
        let pane_x = if sidebar_open {
            (SIDEBAR_W + SEPARATOR_W).min(w)
        } else {
            0.0
        };
        let sidebar_rect = sidebar_open.then_some(RectF {
            x: 0.0,
            y: TITLE_BAR_H,
            w: SIDEBAR_W,
            h: body_h,
        });
        ChromeLayout {
            client: RectF {
                x: 0.0,
                y: 0.0,
                w,
                h,
            },
            title_bar: bar(0.0, w),
            sidebar: sidebar_rect,
            sidebar_parts: sidebar_rect.map(SidebarParts::compute),
            pane: RectF {
                x: pane_x,
                y: TITLE_BAR_H,
                w: w - pane_x,
                h: body_h,
            },
            tabs,
            tab_close,
            new_tab: bar(slot_x(slots), PLUS_W),
            right_icons,
            caption,
            sidebar_toggle: icon(SIDEBAR_TOGGLE_X),
            tab_count,
        }
    }

    /// The tab shown in the visible slot `slot` (`< tabs.len()`) when `active` is the active tab:
    /// the slot's own tab, except for the last slot, which shows `active` when it would not fit
    /// otherwise. A stale `active` (`>= tab_count`) is ignored, so the result is always below
    /// `tab_count`.
    #[must_use]
    pub fn tab_in_slot(&self, slot: usize, active: usize) -> usize {
        if slot + 1 == self.tabs.len() && active >= self.tabs.len() && active < self.tab_count {
            active
        } else {
            slot
        }
    }

    /// The visible slot that shows `tab` when `active` is the active tab, if any.
    #[must_use]
    pub fn slot_of(&self, tab: usize, active: usize) -> Option<usize> {
        (0..self.tabs.len()).find(|&slot| self.tab_in_slot(slot, active) == tab)
    }

    /// The element under the client point `p` (DIPs); `None` for free title bar (it drags the
    /// window) and the pane; in the sidebar, the buttons and the session rows. A tab's close
    /// square only counts on the active tab and on the tab under the pointer; elsewhere it is
    /// part of the tab. The separator after a tab belongs to that tab. A tab index is never
    /// `>= tab_count` nor past `state.tabs`: such a slot hits nothing.
    #[must_use]
    pub fn hit(&self, state: &ChromeState, p: (f32, f32)) -> Option<ChromeHit> {
        if let Some(i) = self.caption.iter().position(|r| r.contains(p)) {
            return Some(ChromeHit::Caption(CAPTION_BUTTONS[i]));
        }
        if let Some(slot) = self
            .tabs
            .iter()
            .position(|&r| with_separator(r).contains(p))
        {
            let tab = self.tab_in_slot(slot, state.active);
            if tab >= state.tabs.len() {
                return None;
            }
            return Some(
                if close_shown(state, tab) && self.tab_close[slot].contains(p) {
                    ChromeHit::TabClose(tab)
                } else {
                    ChromeHit::Tab(tab)
                },
            );
        }
        if self.new_tab.contains(p) {
            return Some(ChromeHit::NewTab);
        }
        if let Some(i) = self.right_icons.iter().position(|r| r.contains(p)) {
            return Some(RIGHT_ICONS[i]);
        }
        if self.sidebar_toggle.contains(p) {
            return Some(ChromeHit::SidebarToggle);
        }
        sidebar::hit(self, state, p)
    }

    /// The title-bar regions in physical client pixels at `scale` pixels per DIP.
    ///
    /// Each rectangle is converted by rounding its *edges* (`round(x * scale)` and
    /// `round((x + w) * scale)`), not its origin and size separately, so rectangles that share
    /// an edge in DIPs share it in pixels too: no gap and no overlap between adjacent ones.
    #[must_use]
    pub fn regions(&self, scale: f32) -> ChromeRegions {
        let px = |r: RectF| to_px(r, scale);
        let mut interactive: Vec<RectPx> =
            self.tabs.iter().map(|&r| px(with_separator(r))).collect();
        interactive.push(px(self.new_tab));
        interactive.push(px(self.sidebar_toggle));
        interactive.extend(self.right_icons.iter().map(|&r| px(r)));
        interactive.extend(self.sidebar.map(px));
        ChromeRegions {
            caption_h: round_px(TITLE_BAR_H * scale),
            minimize: px(self.caption[0]),
            maximize: px(self.caption[1]),
            close: px(self.caption[2]),
            interactive,
            text_area: Some(px(self.pane)),
            ..ChromeRegions::default()
        }
    }
}

/// A tab slot together with the separator after it.
fn with_separator(r: RectF) -> RectF {
    RectF {
        w: r.w + SEPARATOR_W,
        ..r
    }
}

/// Whether the close glyph of `tab` is shown (and can be hit): on the active tab and on the
/// tab under the pointer.
pub(super) fn close_shown(state: &ChromeState, tab: usize) -> bool {
    tab == state.active
        || matches!(state.hover, Some(ChromeHit::Tab(t) | ChromeHit::TabClose(t)) if t == tab)
}

/// How many tab slots are shown in `avail` DIPs for `n` tabs, and their width.
///
/// The width is `avail / n` (minus the separator) capped at `TAB_MAX_W`; when that is below
/// `TAB_MIN_W`, only as many tabs as fit at `TAB_MIN_W` are shown. The decision is taken on the
/// per-tab width itself, never on a product that rounding could push past `avail`. At least
/// one slot is shown whenever there are tabs (the active tab is always visible): if not even
/// one fits at `TAB_MIN_W`, it takes the whole free space.
fn fit_tabs(avail: f32, n: usize) -> (usize, f32) {
    if n == 0 {
        return (0, 0.0);
    }
    #[allow(clippy::cast_precision_loss)]
    let n_f = n as f32;
    let per = avail / n_f - SEPARATOR_W;
    if per >= TAB_MIN_W {
        return (n, per.min(TAB_MAX_W));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let fit = (avail / (TAB_MIN_W + SEPARATOR_W)).floor() as usize;
    if fit == 0 {
        (1, (avail - SEPARATOR_W).max(0.0))
    } else {
        (fit.min(n), TAB_MIN_W)
    }
}

/// A client dimension: negative or not finite counts as zero.
fn dim(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// `v` rounded to the nearest pixel (halves away from zero), saturating at the `i32` range.
fn round_px(v: f32) -> i32 {
    #[allow(clippy::cast_possible_truncation)]
    let px = v.round() as i32;
    px
}

/// `r` in pixels, by its rounded edges (see [`ChromeLayout::regions`]).
fn to_px(r: RectF, scale: f32) -> RectPx {
    let (x0, y0) = (round_px(r.x * scale), round_px(r.y * scale));
    let (x1, y1) = (round_px((r.x + r.w) * scale), round_px((r.y + r.h) * scale));
    RectPx {
        x: x0,
        y: y0,
        w: x1.saturating_sub(x0),
        h: y1.saturating_sub(y0),
    }
}

#[cfg(test)]
mod tests {
    use super::super::theme::{CAPTION_BTN_W, TAB_MIN_W};
    use super::super::{ChromeState, TabKind, TabView};
    use super::*;
    use dolf_render::LogoId;
    use dolf_window::RectPx;

    const CLIENT: (f32, f32) = (1280.0, 800.0);

    fn state(n: usize, active: usize, sidebar_open: bool) -> ChromeState {
        ChromeState {
            tabs: (0..n)
                .map(|i| TabView {
                    title: format!("tab {i}"),
                    logo: LogoId::Terminal,
                    bell: false,
                    kind: TabKind::Terminal,
                })
                .collect(),
            active,
            sidebar_open,
            focused: true,
            ..ChromeState::default()
        }
    }

    fn center(r: RectF) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn layout_with_sidebar_places_pane_right_of_it() {
        let l = ChromeLayout::compute(CLIENT, 1, true);
        assert_eq!(
            l.pane,
            RectF {
                x: 281.0,
                y: 44.0,
                w: 999.0,
                h: 756.0
            }
        );
        assert_eq!(
            l.sidebar,
            Some(RectF {
                x: 0.0,
                y: 44.0,
                w: 280.0,
                h: 756.0
            })
        );
        assert!(near(l.tabs[0].x, 281.0));
    }

    #[test]
    fn layout_without_sidebar_uses_full_width() {
        let l = ChromeLayout::compute(CLIENT, 1, false);
        assert_eq!(l.sidebar, None);
        assert_eq!(
            l.pane,
            RectF {
                x: 0.0,
                y: 44.0,
                w: 1280.0,
                h: 756.0
            }
        );
        assert!(near(l.tabs[0].x, 52.0));
    }

    #[test]
    fn tabs_shrink_then_hide_but_keep_active_visible() {
        for open in [true, false] {
            let l = ChromeLayout::compute(CLIENT, 3, open);
            assert_eq!(l.tabs.len(), 3);
            assert!(l.tabs.iter().all(|t| near(t.w, 200.0)), "{:?}", l.tabs);

            let l = ChromeLayout::compute(CLIENT, 12, open);
            assert_ne!(l.tabs.len(), 0);
            assert!(l.tabs.iter().all(|t| t.w >= TAB_MIN_W));

            let l = ChromeLayout::compute(CLIENT, 40, open);
            assert!(l.tabs.len() < 40);
            assert!(l.tabs.iter().all(|t| t.w >= TAB_MIN_W));
            let shown: Vec<usize> = (0..l.tabs.len()).map(|s| l.tab_in_slot(s, 39)).collect();
            assert!(shown.contains(&39), "{shown:?}");
            // The active tab takes the last slot; the others keep their order.
            assert_eq!(shown.last(), Some(&39));
            assert_eq!(shown[0], 0);
            // An active tab that fits stays in its own slot.
            assert_eq!(l.tab_in_slot(0, 0), 0);

            // Nothing overlaps the new-tab button, which stays left of the right icons.
            let last = l.tabs[l.tabs.len() - 1];
            assert!(last.x + last.w < l.new_tab.x);
            assert!(l.new_tab.x + l.new_tab.w <= l.right_icons[0].x);
        }
    }

    #[test]
    fn caption_buttons_are_right_aligned() {
        let l = ChromeLayout::compute(CLIENT, 1, true);
        assert!(near(l.caption[2].x + CAPTION_BTN_W, l.client.w));
        assert!(near(l.caption[1].x + CAPTION_BTN_W, l.caption[2].x));
        assert!(near(l.caption[0].x + CAPTION_BTN_W, l.caption[1].x));
        assert!(l.caption.iter().all(|r| near(r.h, 44.0) && near(r.y, 0.0)));
        assert!(l.right_icons[2].x + l.right_icons[2].w < l.caption[0].x);
    }

    #[test]
    fn hit_maps_every_element() {
        let l = ChromeLayout::compute(CLIENT, 3, true);
        let s = state(3, 1, true);
        let cases = [
            (l.sidebar_toggle, ChromeHit::SidebarToggle),
            (l.tabs[0], ChromeHit::Tab(0)),
            (l.tabs[2], ChromeHit::Tab(2)),
            (l.tab_close[1], ChromeHit::TabClose(1)),
            (l.new_tab, ChromeHit::NewTab),
            (l.right_icons[0], ChromeHit::Usage),
            (l.right_icons[1], ChromeHit::Activity),
            (l.right_icons[2], ChromeHit::Globe),
            (l.caption[0], ChromeHit::Caption(CaptionButton::Minimize)),
            (l.caption[1], ChromeHit::Caption(CaptionButton::Maximize)),
            (l.caption[2], ChromeHit::Caption(CaptionButton::Close)),
        ];
        for (r, want) in cases {
            assert_eq!(l.hit(&s, center(r)), Some(want), "{r:?}");
        }
        assert_eq!(l.hit(&s, center(l.pane)), None);
        // The "DolfTerm" label and the space after the tabs drag the window.
        assert_eq!(l.hit(&s, (100.0, 22.0)), None);
        assert_eq!(l.hit(&s, (l.new_tab.x + l.new_tab.w + 2.0, 22.0)), None);
    }

    #[test]
    fn tab_close_only_on_active_or_hovered() {
        let l = ChromeLayout::compute(CLIENT, 3, true);
        let mut s = state(3, 0, true);
        assert_eq!(l.hit(&s, center(l.tab_close[1])), Some(ChromeHit::Tab(1)));
        assert_eq!(
            l.hit(&s, center(l.tab_close[0])),
            Some(ChromeHit::TabClose(0))
        );
        s.hover = Some(ChromeHit::Tab(1));
        assert_eq!(
            l.hit(&s, center(l.tab_close[1])),
            Some(ChromeHit::TabClose(1))
        );
        s.hover = Some(ChromeHit::TabClose(2));
        assert_eq!(
            l.hit(&s, center(l.tab_close[2])),
            Some(ChromeHit::TabClose(2))
        );
    }

    #[test]
    fn overflowing_active_tab_hits_through_the_last_slot() {
        let l = ChromeLayout::compute(CLIENT, 40, true);
        let s = state(40, 39, true);
        let last = l.tabs.len() - 1;
        assert_eq!(l.hit(&s, center(l.tabs[last])), Some(ChromeHit::Tab(39)));
        assert_eq!(
            l.hit(&s, center(l.tab_close[last])),
            Some(ChromeHit::TabClose(39))
        );
        assert_eq!(l.slot_of(39, 39), Some(last));
        assert_eq!(l.slot_of(last, 39), None);
        assert_eq!(l.slot_of(0, 39), Some(0));
    }

    #[test]
    #[allow(clippy::cast_possible_truncation)]
    fn regions_mark_tabs_interactive_and_free_caption_not() {
        let l = ChromeLayout::compute(CLIENT, 3, true);
        let r = l.regions(1.0);
        let inside = |p: (i32, i32)| r.interactive.iter().any(|rect| rect.contains(p));
        for t in &l.tabs {
            // Each slot covers its separator too.
            let px = RectPx {
                x: t.x as i32,
                y: t.y as i32,
                w: t.w as i32 + 1,
                h: t.h as i32,
            };
            assert!(r.interactive.contains(&px), "{px:?} in {:?}", r.interactive);
        }
        assert!(inside((
            (l.new_tab.x + 1.0) as i32,
            (l.new_tab.y + 1.0) as i32
        )));
        // Between the globe and the minimise button: free caption.
        let gap = (l.caption[0].x - 4.0) as i32;
        assert!(!inside((gap, 22)));
        assert!(!r.minimize.contains((gap, 22)));
        // The whole sidebar is interactive; the pane is the text area.
        assert!(inside((10, 700)));
        assert_eq!(
            r.text_area,
            Some(RectPx {
                x: 281,
                y: 44,
                w: 999,
                h: 756
            })
        );
        assert_eq!(
            r.close,
            RectPx {
                x: 1234,
                y: 0,
                w: 46,
                h: 44
            }
        );
        assert_eq!(r.caption_h, 44);
    }

    #[test]
    fn separators_belong_to_the_tab_on_their_left() {
        let l = ChromeLayout::compute(CLIENT, 3, true);
        let s = state(3, 0, true);
        for i in 0..3 {
            let sep = (l.tabs[i].x + l.tabs[i].w + 0.5, 22.0);
            assert_eq!(l.hit(&s, sep), Some(ChromeHit::Tab(i)));
        }
        // No pixel between two tabs drags the window, at any scale.
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let l = ChromeLayout::compute((1280.0 / scale, 800.0 / scale), 5, true);
            let r = l.regions(scale);
            let first = r.interactive[0];
            let last = r.interactive[l.tabs.len() - 1];
            for x in first.x..last.x + last.w {
                assert!(
                    r.interactive.iter().any(|rect| rect.contains((x, 10))),
                    "gap at x {x}, scale {scale}"
                );
            }
        }
    }

    #[test]
    fn stale_active_never_yields_a_missing_tab() {
        // The active index is past the tabs (stale state): every slot shows its own tab.
        let l = ChromeLayout::compute(CLIENT, 40, true);
        let last = l.tabs.len() - 1;
        assert_eq!(l.tab_in_slot(last, 50), last);
        assert_eq!(l.tab_in_slot(last, 39), 39);
        let s = state(40, 50, true);
        assert_eq!(l.hit(&s, center(l.tabs[last])), Some(ChromeHit::Tab(last)));
        // State with fewer tabs than the layout: slots past them hit nothing.
        let l = ChromeLayout::compute(CLIENT, 3, true);
        let s = state(2, 7, true);
        assert_eq!(l.hit(&s, center(l.tabs[1])), Some(ChromeHit::Tab(1)));
        assert_eq!(l.hit(&s, center(l.tabs[2])), None);
        for p in l.tabs.iter().chain(&l.tab_close).map(|&r| center(r)) {
            if let Some(ChromeHit::Tab(t) | ChromeHit::TabClose(t)) = l.hit(&s, p) {
                assert!(t < 2);
            }
        }
    }

    #[test]
    fn tab_width_is_not_lost_to_rounding() {
        let l = ChromeLayout::compute((1920.0 / 1.25, 1080.0 / 1.25), 7, true);
        assert_eq!(l.tabs.len(), 7);
        assert!(
            l.tabs.iter().all(|t| (t.w - 136.29).abs() < 0.01),
            "{:?}",
            l.tabs
        );
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn tabs_that_fit_are_all_shown_at_every_size() {
        for scale in [1.0_f32, 1.25, 1.5, 2.0] {
            for px in 600..4001_u32 {
                let w = px as f32 / scale;
                for open in [true, false] {
                    for n in 1..33_usize {
                        let l = ChromeLayout::compute((w, 800.0), n, open);
                        let start = if open { 281.0 } else { 52.0 };
                        let avail = l.right_icons[0].x - 8.0 - 36.0 - start;
                        let per = avail / n as f32 - 1.0;
                        if per >= TAB_MIN_W {
                            assert_eq!(l.tabs.len(), n, "px {px} scale {scale} n {n}");
                            let want = per.min(200.0);
                            assert!(l.tabs.iter().all(|t| near(t.w, want)));
                        } else {
                            assert!(l.tabs.len() < n || n == 1, "px {px} scale {scale} n {n}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn regions_scale_to_pixels() {
        let l = ChromeLayout::compute((1280.0 / 1.5, 800.0 / 1.5), 2, true);
        let r = l.regions(1.5);
        assert_eq!(r.caption_h, 66);
        // Close ends at the client edge; adjacent buttons share an edge (no gap, no overlap).
        assert_eq!(r.close.x + r.close.w, 1280);
        assert_eq!(r.maximize.x + r.maximize.w, r.close.x);
        assert_eq!(r.minimize.x + r.minimize.w, r.maximize.x);
        assert_eq!(r.close.h, 66);
        let area = r.text_area.expect("pane");
        assert_eq!((area.x, area.y), (422, 66));
        assert_eq!((area.x + area.w, area.y + area.h), (1280, 800));
    }

    #[test]
    fn tiny_client_keeps_one_tab_visible() {
        let l = ChromeLayout::compute((640.0, 400.0), 5, true);
        assert_eq!(l.tabs.len(), 1);
        assert_eq!(l.tab_in_slot(0, 4), 4);
        assert!(l.tabs[0].w >= 0.0);
        let l = ChromeLayout::compute((0.0, 0.0), 1, true);
        assert_eq!(l.pane.h, 0.0);
        assert!(l.pane.w >= 0.0);
    }

    #[test]
    fn no_tabs_puts_new_tab_at_the_start() {
        let l = ChromeLayout::compute(CLIENT, 0, false);
        assert!(l.tabs.is_empty() && l.tab_close.is_empty());
        assert!(near(l.new_tab.x, 52.0));
    }
}
