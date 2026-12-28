//! Dragging a separator.

use dolf_window::RectPx;

use super::geometry::{along, cells, clamp_sep};
use super::nodes::{Kind, Node};
use super::{MIN_COLS, MIN_ROWS, PaneTree, Separator, SplitDir};

#[cfg(test)]
thread_local! {
    /// How many candidate sizes [`PaneTree::drag`] has tried on this thread (tests only).
    pub(super) static DRAG_TRIALS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl PaneTree {
    /// Moves the separator `sep` (from a layout of this tree in `area`) so its line starts at
    /// `to_px` (x for a `Right` split, y for `Down`). The move stops where any pane of either
    /// half would drop below [`MIN_COLS`] x [`MIN_ROWS`] cells of size `cell` (a pane already
    /// smaller is not made smaller); when the split cannot hold two minimum panes, or the split
    /// `sep` names no longer exists, nothing moves.
    pub fn drag(&mut self, sep: &Separator, to_px: i32, area: RectPx, cell: (u32, u32)) {
        self.drag_within(sep, to_px, area, cell, |_| true);
    }

    /// [`PaneTree::drag`] that also stops where `fits` rejects the moved tree. `fits` must be
    /// monotonic: if it accepts a line position it accepts every position between it and the
    /// current one (as any per-pane minimum is).
    pub fn drag_within(
        &mut self,
        sep: &Separator,
        to_px: i32,
        area: RectPx,
        cell: (u32, u32),
        fits: impl Fn(&PaneTree) -> bool,
    ) {
        let Some(node_index) = self.split_between(sep.between) else {
            return;
        };
        let Some(Node {
            kind: Kind::Split { dir, a, .. },
            ..
        }) = self.nodes.get(node_index).copied()
        else {
            return;
        };
        if dir != sep.dir {
            return;
        }
        let sep_px = u32::try_from(match dir {
            SplitDir::Right => sep.rect.w,
            SplitDir::Down => sep.rect.h,
        })
        .unwrap_or(0);
        let rects = self.rects(area, sep_px);
        let node = rects[node_index];
        let (origin, span) = along(node, dir);
        let avail = (span - clamp_sep(sep_px, span)).max(0);
        let (cw, ch) = (cell.0.max(1), cell.1.max(1));
        let unit = match dir {
            SplitDir::Right => i64::from(cw) * i64::from(MIN_COLS),
            SplitDir::Down => i64::from(ch) * i64::from(MIN_ROWS),
        };
        if i64::from(avail) < 2 * unit {
            return;
        }
        let current = along(rects[a], dir).1;
        let wanted = (i64::from(to_px) - i64::from(origin)).clamp(0, i64::from(avail));
        let wanted = i32::try_from(wanted).unwrap_or(current);
        let before: Vec<(usize, (u16, u16))> = self
            .subtree_leaves(node_index)
            .into_iter()
            .map(|i| (i, cells(rects[i], cell)))
            .collect();
        let candidate = |size: i32| {
            #[cfg(test)]
            DRAG_TRIALS.with(|n| n.set(n.get() + 1));
            let mut next = self.clone();
            next.set_ratio(node_index, size, avail);
            let after = next.rects(area, sep_px);
            let ok = before.iter().all(|&(i, (c0, r0))| {
                let (c, r) = cells(after[i], cell);
                c >= c0.min(MIN_COLS) && r >= r0.min(MIN_ROWS)
            }) && fits(&next);
            ok.then_some(next)
        };
        if let Some(next) = candidate(wanted) {
            *self = next;
            return;
        }
        // Every pane shrinks monotonically as the line moves away from where it is, so the
        // sizes that fit run from the current one towards `wanted`: bisect for the farthest.
        let (mut good, mut bad) = (current, wanted);
        while (bad - good).abs() > 1 {
            let mid = good + (bad - good) / 2;
            if candidate(mid).is_some() {
                good = mid;
            } else {
                bad = mid;
            }
        }
        if let Some(next) = candidate(good) {
            *self = next;
        }
    }
}
