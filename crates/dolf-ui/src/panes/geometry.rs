//! Pixel arithmetic of the panes: sizes, separators and overlaps.

use dolf_window::RectPx;

use super::{MIN_COLS, MIN_ROWS, SplitDir};

/// Width of a separator in physical pixels, used by [`PaneTree::split`] to check the minimum.
pub(super) const SEPARATOR_PX: u32 = 1;

/// The start and length of `r` along the axis a `dir` split divides.
pub(super) fn along(r: RectPx, dir: SplitDir) -> (i32, i32) {
    match dir {
        SplitDir::Right => (r.x, r.w.max(0)),
        SplitDir::Down => (r.y, r.h.max(0)),
    }
}

pub(super) fn clamp_sep(sep_px: u32, span: i32) -> i32 {
    i32::try_from(sep_px).unwrap_or(i32::MAX).min(span.max(0))
}

/// `round(avail * ratio)` clamped to `0..=avail`.
pub(super) fn split_size(avail: i32, ratio: f32) -> i32 {
    let ratio = if ratio.is_finite() {
        f64::from(ratio).clamp(0.0, 1.0)
    } else {
        0.5
    };
    #[allow(clippy::cast_possible_truncation)]
    let v = (f64::from(avail) * ratio).round() as i32;
    v.clamp(0, avail.max(0))
}

pub(super) fn separator_rect(node: RectPx, a: RectPx, dir: SplitDir, sep_px: u32) -> RectPx {
    match dir {
        SplitDir::Right => RectPx {
            x: a.x.saturating_add(a.w),
            w: clamp_sep(sep_px, node.w),
            ..node
        },
        SplitDir::Down => RectPx {
            y: a.y.saturating_add(a.h),
            h: clamp_sep(sep_px, node.h),
            ..node
        },
    }
}

/// Whole cells of size `cell` that fit in `r`, saturated to `u16`.
pub(super) fn cells(r: RectPx, cell: (u32, u32)) -> (u16, u16) {
    let count = |px: i32, c: u32| {
        let n = u32::try_from(px.max(0)).unwrap_or(0) / c.max(1);
        u16::try_from(n).unwrap_or(u16::MAX)
    };
    (count(r.w, cell.0), count(r.h, cell.1))
}

pub(super) fn fits(r: RectPx, cell: (u32, u32)) -> bool {
    let (c, rows) = cells(r, cell);
    c >= MIN_COLS && rows >= MIN_ROWS
}

pub(super) fn right(r: RectPx) -> i64 {
    i64::from(r.x) + i64::from(r.w.max(0))
}

pub(super) fn bottom(r: RectPx) -> i64 {
    i64::from(r.y) + i64::from(r.h.max(0))
}

/// The distance from an edge at `near` to the facing edge at `far`, when `far` is not behind it.
pub(super) fn gap(near: i64, far: i64) -> Option<i64> {
    (far >= near).then_some(far - near)
}

pub(super) fn overlap_x(a: RectPx, b: RectPx) -> i64 {
    right(a).min(right(b)) - i64::from(a.x).max(i64::from(b.x))
}

pub(super) fn overlap_y(a: RectPx, b: RectPx) -> i64 {
    bottom(a).min(bottom(b)) - i64::from(a.y).max(i64::from(b.y))
}
