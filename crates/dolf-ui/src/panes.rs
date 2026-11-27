//! The split panes of a tab: a binary tree of panes, its pixel layout, separator drags, focus
//! moves between neighbours and hit testing (E12).
//!
//! Pure arithmetic in physical client pixels; no sessions, windows or GPU. The rects of a
//! [`PaneLayout`] are valid only until the tree next changes; a [`Separator`] names its split by
//! the panes on either side, so a stale one drags that same split or nothing.

use dolf_window::RectPx;

/// Most panes in one tab (E12).
pub const MAX_PANES: usize = 8;
/// Fewest columns a pane may have after a split or a separator drag (E12).
pub const MIN_COLS: u16 = 20;
/// Fewest rows a pane may have after a split or a separator drag (E12).
pub const MIN_ROWS: u16 = 5;

/// Width of a separator in physical pixels, used by [`PaneTree::split`] to check the minimum.
const SEPARATOR_PX: u32 = 1;

/// Identifies a pane within the app; the tree never makes ids up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PaneId(pub u64);

/// How a pane is split: `Right` puts the new pane to the right (a vertical separator), `Down`
/// below it (a horizontal separator).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDir {
    Right,
    Down,
}

/// A direction to move the focus to the neighbouring pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusDir {
    Left,
    Right,
    Up,
    Down,
}

/// The line between the two halves of a split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Separator {
    pub rect: RectPx,
    /// The split whose halves it divides.
    pub dir: SplitDir,
    /// The split it belongs to, for [`PaneTree::drag`]: the last pane (in reading order) of its
    /// left or top half and the first pane of its right or bottom half. A split is the only
    /// boundary between those two consecutive panes, so this key names the same split (or none)
    /// whatever else is later split or closed.
    pub between: (PaneId, PaneId),
}

/// Where every pane and separator of a tree lies in an area.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PaneLayout {
    /// Every pane, in reading order.
    pub panes: Vec<(PaneId, RectPx)>,
    pub separators: Vec<Separator>,
}

/// What lies under a point of a [`PaneLayout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneHit {
    Pane(PaneId),
    /// An index into [`PaneLayout::separators`].
    Separator(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Leaf(PaneId),
    /// `a` is the left or top half; `ratio` is its share of the space without the separator.
    Split {
        dir: SplitDir,
        ratio: f32,
        a: usize,
        b: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Node {
    kind: Kind,
    parent: Option<usize>,
}

/// A binary tree of panes kept in an arena; the root is node 0. It always holds at least one
/// pane.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneTree {
    nodes: Vec<Node>,
}

impl PaneTree {
    /// A tree with one pane.
    #[must_use]
    pub fn new(root: PaneId) -> Self {
        Self {
            nodes: vec![Node {
                kind: Kind::Leaf(root),
                parent: None,
            }],
        }
    }

    /// Every pane in reading order (left before right, top before bottom).
    #[must_use]
    pub fn leaves(&self) -> Vec<PaneId> {
        let mut out = Vec::with_capacity(self.nodes.len());
        self.walk(0, &mut |kind| {
            if let Kind::Leaf(id) = kind {
                out.push(id);
            }
        });
        out
    }

    /// How many panes the tree holds (at least 1).
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes
            .iter()
            .filter(|n| matches!(n.kind, Kind::Leaf(_)))
            .count()
    }

    /// Never true: a tree always holds a pane.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }

    #[must_use]
    pub fn contains(&self, pane: PaneId) -> bool {
        self.leaf(pane).is_some()
    }

    /// The side to split `rect` along so both halves stay as square as possible: `Right` when it
    /// is at least as wide as it is tall, else `Down`.
    #[must_use]
    pub fn auto_dir(rect: RectPx) -> SplitDir {
        if rect.w >= rect.h {
            SplitDir::Right
        } else {
            SplitDir::Down
        }
    }

    /// Splits `target` 50/50, putting `new` to its right or below it. Returns `false` and leaves
    /// the tree untouched when the tab already has [`MAX_PANES`], `target` is unknown, `new` is
    /// already in the tree, or either half would be smaller than [`MIN_COLS`] x [`MIN_ROWS`]
    /// cells of size `cell` in `area`.
    pub fn split(
        &mut self,
        target: PaneId,
        dir: SplitDir,
        new: PaneId,
        area: RectPx,
        cell: (u32, u32),
    ) -> bool {
        if self.len() >= MAX_PANES || self.contains(new) {
            return false;
        }
        let Some(t) = self.leaf(target) else {
            return false;
        };
        let mut next = self.clone();
        let (a, b) = (next.nodes.len(), next.nodes.len() + 1);
        next.nodes.push(Node {
            kind: Kind::Leaf(target),
            parent: Some(t),
        });
        next.nodes.push(Node {
            kind: Kind::Leaf(new),
            parent: Some(t),
        });
        next.nodes[t].kind = Kind::Split {
            dir,
            ratio: 0.5,
            a,
            b,
        };
        let rects = next.rects(area, SEPARATOR_PX);
        if !fits(rects[a], cell) || !fits(rects[b], cell) {
            return false;
        }
        *self = next;
        true
    }

    /// Removes `pane`: its sibling takes the parent's place, and the sibling's first pane (in
    /// reading order) is returned to take the focus. `None`, with the tree untouched, when
    /// `pane` is the root (the only pane) or unknown.
    pub fn remove(&mut self, pane: PaneId) -> Option<PaneId> {
        let leaf = self.leaf(pane)?;
        let parent = self.nodes[leaf].parent?;
        let Kind::Split { a, b, .. } = self.nodes[parent].kind else {
            return None;
        };
        let sibling = if a == leaf { b } else { a };
        self.nodes[parent].kind = self.nodes[sibling].kind;
        if let Kind::Split { a, b, .. } = self.nodes[parent].kind {
            self.nodes[a].parent = Some(parent);
            self.nodes[b].parent = Some(parent);
        }
        let map = self.compact();
        self.first_leaf(map[parent])
    }

    /// Lays the tree out in `area` with `sep_px`-wide separators between the halves of every
    /// split. Halves are whole pixels with no gaps; with no room every size is 0, never negative.
    #[must_use]
    pub fn layout(&self, area: RectPx, sep_px: u32) -> PaneLayout {
        let rects = self.rects(area, sep_px);
        let mut layout = PaneLayout::default();
        self.walk_nodes(0, &mut |i, kind| match kind {
            Kind::Leaf(id) => layout.panes.push((id, rects[i])),
            Kind::Split { dir, a, b, .. } => {
                let sep = separator_rect(rects[i], rects[a], dir, sep_px);
                if let (Some(first), Some(second)) = (self.last_leaf(a), self.first_leaf(b)) {
                    layout.separators.push(Separator {
                        rect: sep,
                        dir,
                        between: (first, second),
                    });
                }
            }
        });
        layout
    }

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

    /// The pane next to `from` in direction `dir`: of the panes whose facing edge is nearest
    /// `from` on that side and overlaps it, the one sharing the longest edge; on a tie the
    /// topmost or leftmost.
    #[must_use]
    pub fn neighbour(layout: &PaneLayout, from: PaneId, dir: FocusDir) -> Option<PaneId> {
        let f = layout.panes.iter().find(|(p, _)| *p == from)?.1;
        let mut best: Option<(i64, i64, i64, PaneId)> = None;
        for &(id, r) in &layout.panes {
            if id == from {
                continue;
            }
            let (gap, shared, coord) = match dir {
                FocusDir::Left => (
                    gap(right(r), i64::from(f.x)),
                    overlap_y(f, r),
                    i64::from(r.y),
                ),
                FocusDir::Right => (
                    gap(right(f), i64::from(r.x)),
                    overlap_y(f, r),
                    i64::from(r.y),
                ),
                FocusDir::Up => (
                    gap(bottom(r), i64::from(f.y)),
                    overlap_x(f, r),
                    i64::from(r.x),
                ),
                FocusDir::Down => (
                    gap(bottom(f), i64::from(r.y)),
                    overlap_x(f, r),
                    i64::from(r.x),
                ),
            };
            let Some(gap) = gap else { continue };
            if shared <= 0 {
                continue;
            }
            let better = best.is_none_or(|(g, s, c, _)| (gap, -shared, coord) < (g, -s, c));
            if better {
                best = Some((gap, shared, coord, id));
            }
        }
        best.map(|(_, _, _, id)| id)
    }

    /// What lies under `p`. A separator wins within its grab zone: up to `grab_px / 2` pixels
    /// either side of its line (±3 px for 6 px), along its whole length.
    #[must_use]
    pub fn hit(layout: &PaneLayout, p: (i32, i32), grab_px: u32) -> Option<PaneHit> {
        let (x, y) = (i64::from(p.0), i64::from(p.1));
        let mut best: Option<(i64, usize)> = None;
        for (i, s) in layout.separators.iter().enumerate() {
            let r = s.rect;
            let (across, thick, lo, hi, pos) = match s.dir {
                SplitDir::Right => (x, r.w, i64::from(r.y), bottom(r), y),
                SplitDir::Down => (y, r.h, i64::from(r.x), right(r), x),
            };
            if pos < lo || pos >= hi {
                continue;
            }
            let start = match s.dir {
                SplitDir::Right => i64::from(r.x),
                SplitDir::Down => i64::from(r.y),
            };
            let thick = i64::from(thick.max(0));
            if thick == 0 {
                continue;
            }
            let end = start + thick - 1;
            let dist = (start - across).max(across - end).max(0);
            let inside = 2 * dist <= i64::from(grab_px);
            if inside && best.is_none_or(|(d, _)| dist < d) {
                best = Some((dist, i));
            }
        }
        if let Some((_, i)) = best {
            return Some(PaneHit::Separator(i));
        }
        layout
            .panes
            .iter()
            .find(|(_, r)| r.contains(p))
            .map(|&(id, _)| PaneHit::Pane(id))
    }

    fn leaf(&self, pane: PaneId) -> Option<usize> {
        self.nodes.iter().position(|n| n.kind == Kind::Leaf(pane))
    }

    /// The split node whose halves meet between `between.0` and `between.1`.
    fn split_between(&self, between: (PaneId, PaneId)) -> Option<usize> {
        self.nodes.iter().position(|n| match n.kind {
            Kind::Split { a, b, .. } => {
                self.last_leaf(a) == Some(between.0) && self.first_leaf(b) == Some(between.1)
            }
            Kind::Leaf(_) => false,
        })
    }

    fn last_leaf(&self, mut i: usize) -> Option<PaneId> {
        loop {
            match self.nodes.get(i)?.kind {
                Kind::Leaf(id) => return Some(id),
                Kind::Split { b, .. } => i = b,
            }
        }
    }

    fn first_leaf(&self, mut i: usize) -> Option<PaneId> {
        loop {
            match self.nodes.get(i)?.kind {
                Kind::Leaf(id) => return Some(id),
                Kind::Split { a, .. } => i = a,
            }
        }
    }

    /// Visits every node from `i` in reading order (a split before its halves).
    fn walk(&self, i: usize, f: &mut impl FnMut(Kind)) {
        self.walk_nodes(i, &mut |_, kind| f(kind));
    }

    fn walk_nodes(&self, i: usize, f: &mut impl FnMut(usize, Kind)) {
        let Some(node) = self.nodes.get(i) else {
            return;
        };
        f(i, node.kind);
        if let Kind::Split { a, b, .. } = node.kind {
            self.walk_nodes(a, f);
            self.walk_nodes(b, f);
        }
    }

    fn subtree_leaves(&self, i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        self.walk_nodes(i, &mut |j, kind| {
            if matches!(kind, Kind::Leaf(_)) {
                out.push(j);
            }
        });
        out
    }

    /// The rectangle of every node, indexed like the arena.
    fn rects(&self, area: RectPx, sep_px: u32) -> Vec<RectPx> {
        let mut rects = vec![RectPx::default(); self.nodes.len()];
        let root = RectPx {
            w: area.w.max(0),
            h: area.h.max(0),
            ..area
        };
        self.place(0, root, sep_px, &mut rects);
        rects
    }

    fn place(&self, i: usize, r: RectPx, sep_px: u32, rects: &mut [RectPx]) {
        let Some(node) = self.nodes.get(i) else {
            return;
        };
        rects[i] = r;
        let Kind::Split { dir, ratio, a, b } = node.kind else {
            return;
        };
        let (_, span) = along(r, dir);
        let sep = clamp_sep(sep_px, span);
        let avail = (span - sep).max(0);
        let first = split_size(avail, ratio);
        let second = avail - first;
        let (ra, rb) = match dir {
            SplitDir::Right => (
                RectPx { w: first, ..r },
                RectPx {
                    x: r.x.saturating_add(first + sep),
                    w: second,
                    ..r
                },
            ),
            SplitDir::Down => (
                RectPx { h: first, ..r },
                RectPx {
                    y: r.y.saturating_add(first + sep),
                    h: second,
                    ..r
                },
            ),
        };
        self.place(a, ra, sep_px, rects);
        self.place(b, rb, sep_px, rects);
    }

    fn set_ratio(&mut self, node: usize, size: i32, avail: i32) {
        if let Some(Node {
            kind: Kind::Split { ratio, .. },
            ..
        }) = self.nodes.get_mut(node)
        {
            #[allow(clippy::cast_possible_truncation)]
            let r = if avail > 0 {
                (f64::from(size) / f64::from(avail)) as f32
            } else {
                0.5
            };
            *ratio = r.clamp(0.0, 1.0);
        }
    }

    /// Drops unreachable nodes, renumbering the arena from the root; returns the new index of
    /// every old node (`usize::MAX` for a dropped one).
    fn compact(&mut self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.nodes.len());
        self.walk_nodes(0, &mut |i, _| order.push(i));
        let mut map = vec![usize::MAX; self.nodes.len()];
        for (new, &old) in order.iter().enumerate() {
            map[old] = new;
        }
        let nodes = order
            .iter()
            .map(|&old| {
                let n = self.nodes[old];
                let kind = match n.kind {
                    Kind::Split { dir, ratio, a, b } => Kind::Split {
                        dir,
                        ratio,
                        a: map[a],
                        b: map[b],
                    },
                    leaf @ Kind::Leaf(_) => leaf,
                };
                Node {
                    kind,
                    parent: n.parent.map(|p| map[p]),
                }
            })
            .collect();
        self.nodes = nodes;
        map
    }
}

/// The start and length of `r` along the axis a `dir` split divides.
fn along(r: RectPx, dir: SplitDir) -> (i32, i32) {
    match dir {
        SplitDir::Right => (r.x, r.w.max(0)),
        SplitDir::Down => (r.y, r.h.max(0)),
    }
}

fn clamp_sep(sep_px: u32, span: i32) -> i32 {
    i32::try_from(sep_px).unwrap_or(i32::MAX).min(span.max(0))
}

/// `round(avail * ratio)` clamped to `0..=avail`.
fn split_size(avail: i32, ratio: f32) -> i32 {
    let ratio = if ratio.is_finite() {
        f64::from(ratio).clamp(0.0, 1.0)
    } else {
        0.5
    };
    #[allow(clippy::cast_possible_truncation)]
    let v = (f64::from(avail) * ratio).round() as i32;
    v.clamp(0, avail.max(0))
}

fn separator_rect(node: RectPx, a: RectPx, dir: SplitDir, sep_px: u32) -> RectPx {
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
fn cells(r: RectPx, cell: (u32, u32)) -> (u16, u16) {
    let count = |px: i32, c: u32| {
        let n = u32::try_from(px.max(0)).unwrap_or(0) / c.max(1);
        u16::try_from(n).unwrap_or(u16::MAX)
    };
    (count(r.w, cell.0), count(r.h, cell.1))
}

fn fits(r: RectPx, cell: (u32, u32)) -> bool {
    let (c, rows) = cells(r, cell);
    c >= MIN_COLS && rows >= MIN_ROWS
}

fn right(r: RectPx) -> i64 {
    i64::from(r.x) + i64::from(r.w.max(0))
}

fn bottom(r: RectPx) -> i64 {
    i64::from(r.y) + i64::from(r.h.max(0))
}

/// The distance from an edge at `near` to the facing edge at `far`, when `far` is not behind it.
fn gap(near: i64, far: i64) -> Option<i64> {
    (far >= near).then_some(far - near)
}

fn overlap_x(a: RectPx, b: RectPx) -> i64 {
    right(a).min(right(b)) - i64::from(a.x).max(i64::from(b.x))
}

fn overlap_y(a: RectPx, b: RectPx) -> i64 {
    bottom(a).min(bottom(b)) - i64::from(a.y).max(i64::from(b.y))
}

#[cfg(test)]
thread_local! {
    /// How many candidate sizes [`PaneTree::drag`] has tried on this thread (tests only).
    static DRAG_TRIALS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;
