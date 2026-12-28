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
    AFTER_TOGGLE_X, CAPTION_BTN_W, PLUS_W, PROJECT_BAR_H, RIGHT_GAP, RIGHT_ICON, RIGHT_ICON_STRIDE,
    SEPARATOR_W, SIDEBAR_TOGGLE_X, SIDEBAR_W, TAB_CLOSE, TAB_CLOSE_PAD, TAB_MAX_W, TAB_MIN_W,
    TITLE_BAR_H,
};
use super::{ChromeHit, ChromeState, filter};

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
    /// Everything below the title bar and right of the sidebar: where a view goes.
    pub pane: RectF,
    /// The top of `pane` over a terminal: what it says is in [`crate::project_bar`].
    pub project_bar: RectF,
    /// The rest of `pane`, where the panes of a terminal go.
    pub terminal: RectF,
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
        let pane = RectF {
            x: pane_x,
            y: TITLE_BAR_H,
            w: w - pane_x,
            h: body_h,
        };
        let project_h = PROJECT_BAR_H.min(body_h);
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
            pane,
            project_bar: RectF {
                h: project_h,
                ..pane
            },
            terminal: RectF {
                y: pane.y + project_h,
                h: body_h - project_h,
                ..pane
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

    /// The rectangle of the button `hit`, where its tooltip goes, while `active` is the active
    /// tab. Only the buttons that have a tooltip answer.
    #[must_use]
    pub fn button_rect(&self, hit: ChromeHit, active: usize) -> Option<RectF> {
        match hit {
            ChromeHit::SidebarToggle => Some(self.sidebar_toggle),
            ChromeHit::NewTab => Some(self.new_tab),
            ChromeHit::TabClose(tab) => self
                .slot_of(tab, active)
                .and_then(|slot| self.tab_close.get(slot).copied()),
            ChromeHit::Usage => Some(self.right_icons[0]),
            ChromeHit::Activity => Some(self.right_icons[1]),
            ChromeHit::Globe => Some(self.right_icons[2]),
            ChromeHit::Caption(CaptionButton::Minimize) => Some(self.caption[0]),
            ChromeHit::Caption(CaptionButton::Maximize) => Some(self.caption[1]),
            ChromeHit::Caption(CaptionButton::Close) => Some(self.caption[2]),
            ChromeHit::Folder => self.sidebar_parts.map(|p| p.folder),
            ChromeHit::Status(status) => self
                .sidebar_parts
                .and_then(|p| filter::status_rect(p.segments, status)),
            ChromeHit::Tab(_)
            | ChromeHit::NewSession
            | ChromeHit::Search
            | ChromeHit::SessionRow { .. } => None,
        }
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
            text_area: Some(px(self.terminal)),
            text_fields: self.sidebar_parts.iter().map(|p| px(p.search)).collect(),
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
mod tests;
