use super::*;

const A: PaneId = PaneId(1);
const B: PaneId = PaneId(2);
const C: PaneId = PaneId(3);
const CELL: (u32, u32) = (10, 20);

fn rect(x: i32, y: i32, w: i32, h: i32) -> RectPx {
    RectPx { x, y, w, h }
}

fn rect_of(layout: &PaneLayout, id: PaneId) -> RectPx {
    layout
        .panes
        .iter()
        .find(|(p, _)| *p == id)
        .map(|(_, r)| *r)
        .expect("pane in layout")
}

fn overlaps(a: RectPx, b: RectPx) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// `[A | [B / C]]` in a 1000 x 600 area.
fn a_right_of_b_over_c(area: RectPx) -> PaneTree {
    let mut t = PaneTree::new(A);
    assert!(t.split(A, SplitDir::Right, B, area, CELL));
    assert!(t.split(B, SplitDir::Down, C, area, CELL));
    t
}

#[test]
fn split_then_layout_tiles_the_area() {
    let area = rect(0, 0, 1000, 600);
    let mut t = PaneTree::new(A);
    assert_eq!(t.leaves(), vec![A]);
    assert!(t.split(A, SplitDir::Right, B, area, CELL));
    assert_eq!(t.leaves(), vec![A, B]);
    assert_eq!(t.len(), 2);
    assert!(t.contains(B) && !t.contains(C));
    let lay = t.layout(area, 1);
    let (a, b) = (rect_of(&lay, A), rect_of(&lay, B));
    assert_eq!(a.w + b.w, 999);
    assert_eq!((a.h, b.h), (600, 600));
    assert_eq!((a.x, a.y, b.y), (0, 0, 0));
    assert_eq!(b.x, a.w + 1);
    assert!(!overlaps(a, b));
    assert_eq!(lay.separators.len(), 1);
    let sep = lay.separators[0];
    assert_eq!(sep.dir, SplitDir::Right);
    assert_eq!(sep.rect, rect(a.w, 0, 1, 600));
    assert!(!overlaps(sep.rect, a) && !overlaps(sep.rect, b));
    // A second split keeps tiling with no gaps.
    assert!(t.split(B, SplitDir::Down, C, area, CELL));
    let lay = t.layout(area, 1);
    let (b, c) = (rect_of(&lay, B), rect_of(&lay, C));
    assert_eq!(b.h + 1 + c.h, 600);
    assert_eq!(c.y, b.y + b.h + 1);
    assert_eq!((b.x, b.w), (c.x, c.w));
    assert_eq!(t.leaves(), vec![A, B, C]);
    // auto_dir splits along the longer side.
    assert_eq!(PaneTree::auto_dir(rect(0, 0, 100, 100)), SplitDir::Right);
    assert_eq!(PaneTree::auto_dir(rect(0, 0, 99, 100)), SplitDir::Down);
}

#[test]
fn split_is_refused_below_the_minimum_or_at_eight() {
    let small = rect(0, 0, 300, 200);
    let mut t = PaneTree::new(A);
    // 300 px / 2 = 15 columns each, below 20.
    assert!(!t.split(A, SplitDir::Right, B, small, CELL));
    assert_eq!(t.leaves(), vec![A]);
    // (200 - 1) px / 2 leaves one half 4 rows tall; (201 - 1) px gives 5 rows each, exactly the
    // minimum.
    assert!(!t.split(A, SplitDir::Down, B, small, CELL));
    assert!(t.split(A, SplitDir::Down, B, rect(0, 0, 300, 201), CELL));
    // Unknown target, or an id already in the tree.
    assert!(!t.split(PaneId(99), SplitDir::Down, C, small, CELL));
    assert!(!t.split(A, SplitDir::Down, B, rect(0, 0, 4000, 4000), CELL));

    let big = rect(0, 0, 4000, 4000);
    let mut t = PaneTree::new(PaneId(0));
    for n in 1..MAX_PANES as u64 {
        let dir = if n % 2 == 0 {
            SplitDir::Down
        } else {
            SplitDir::Right
        };
        assert!(t.split(PaneId(n - 1), dir, PaneId(n), big, CELL));
    }
    assert_eq!(t.len(), MAX_PANES);
    let before = t.leaves();
    assert!(!t.split(PaneId(0), SplitDir::Down, PaneId(100), big, CELL));
    assert_eq!(t.leaves(), before);
    assert_eq!(t.layout(big, 1), t.layout(big, 1));
}

#[test]
fn remove_collapses_and_returns_the_sibling() {
    let area = rect(0, 0, 1000, 600);
    let mut t = a_right_of_b_over_c(area);
    assert_eq!(t.remove(B), Some(C));
    assert_eq!(t.leaves(), vec![A, C]);
    let l = t.layout(area, 1);
    assert_eq!(rect_of(&l, C).h, 600, "C takes B's place");
    assert_eq!(l.separators.len(), 1);
    assert_eq!(t.remove(PaneId(99)), None);
    // Removing a pane whose sibling is a subtree returns that subtree's first pane.
    let mut t = a_right_of_b_over_c(area);
    assert_eq!(t.remove(A), Some(B));
    assert_eq!(t.leaves(), vec![B, C]);
    assert_eq!(rect_of(&t.layout(area, 1), B).w, 1000);
    // The root (the only pane) is never removed.
    let mut t = PaneTree::new(A);
    assert_eq!(t.remove(A), None);
    assert_eq!(t.leaves(), vec![A]);
}

#[test]
fn neighbour_picks_the_largest_shared_edge() {
    // A across the top, B | C below, with equal halves.
    let area = rect(0, 0, 1001, 601);
    let mut t = PaneTree::new(A);
    assert!(t.split(A, SplitDir::Down, B, area, CELL));
    assert!(t.split(B, SplitDir::Right, C, area, CELL));
    let l = t.layout(area, 1);
    assert_eq!(rect_of(&l, B).w, rect_of(&l, C).w);
    assert_eq!(PaneTree::neighbour(&l, A, FocusDir::Down), Some(B));
    assert_eq!(PaneTree::neighbour(&l, C, FocusDir::Up), Some(A));
    assert_eq!(PaneTree::neighbour(&l, B, FocusDir::Left), None);
    assert_eq!(PaneTree::neighbour(&l, B, FocusDir::Right), Some(C));
    assert_eq!(PaneTree::neighbour(&l, C, FocusDir::Left), Some(B));
    assert_eq!(PaneTree::neighbour(&l, A, FocusDir::Up), None);
    assert_eq!(PaneTree::neighbour(&l, PaneId(99), FocusDir::Up), None);
    // The larger shared edge wins over the left one.
    let area = rect(0, 0, 1000, 600);
    let mut t = PaneTree::new(A);
    assert!(t.split(A, SplitDir::Down, B, area, CELL));
    assert!(t.split(B, SplitDir::Right, C, area, CELL));
    let l = t.layout(area, 1);
    let sep = l
        .separators
        .iter()
        .copied()
        .find(|s| s.dir == SplitDir::Right)
        .expect("vertical separator");
    t.drag(&sep, 300, area, CELL);
    let l = t.layout(area, 1);
    assert!(rect_of(&l, C).w > rect_of(&l, B).w);
    assert_eq!(PaneTree::neighbour(&l, A, FocusDir::Down), Some(C));
}

#[test]
fn drag_stops_at_the_minimum() {
    let area = rect(0, 0, 1000, 600);
    let mut t = PaneTree::new(A);
    assert!(t.split(A, SplitDir::Right, B, area, CELL));
    let sep = t.layout(area, 1).separators[0];
    t.drag(&sep, 0, area, CELL);
    let l = t.layout(area, 1);
    assert_eq!(rect_of(&l, A).w, 200, "20 columns exactly");
    let sep = l.separators[0];
    t.drag(&sep, 10_000, area, CELL);
    let l = t.layout(area, 1);
    assert_eq!(rect_of(&l, B).w, 200);
    let sep = l.separators[0];
    t.drag(&sep, 600, area, CELL);
    assert_eq!(rect_of(&t.layout(area, 1), A).w, 600);
    // A nested split keeps its own minimum when an outer separator moves.
    let mut t = a_right_of_b_over_c(area);
    let mut l = t.layout(area, 1);
    let inner = l
        .separators
        .iter()
        .copied()
        .find(|s| s.dir == SplitDir::Down)
        .expect("inner");
    t.drag(&inner, 0, area, CELL);
    l = t.layout(area, 1);
    assert_eq!(rect_of(&l, B).h, 100, "5 rows exactly");
    // An area smaller than two minimums moves nothing.
    let mut t = PaneTree::new(A);
    assert!(t.split(A, SplitDir::Right, B, area, CELL));
    let tiny = rect(0, 0, 300, 600);
    let sep = t.layout(tiny, 1).separators[0];
    let before = t.layout(tiny, 1);
    t.drag(&sep, 0, tiny, CELL);
    assert_eq!(t.layout(tiny, 1), before);
    // A separator from another tree (unknown node) is ignored.
    let bogus = Separator {
        rect: rect(0, 0, 1, 1),
        dir: SplitDir::Right,
        node: 77,
    };
    t.drag(&bogus, 0, area, CELL);
    assert_eq!(t.layout(tiny, 1), before);
}

#[test]
fn hit_prefers_the_separator_grab_zone() {
    let area = rect(0, 0, 1000, 600);
    let mut t = PaneTree::new(A);
    assert!(t.split(A, SplitDir::Right, B, area, CELL));
    let l = t.layout(area, 1);
    let x = l.separators[0].rect.x;
    assert_eq!(PaneTree::hit(&l, (x, 300), 6), Some(PaneHit::Separator(0)));
    assert_eq!(
        PaneTree::hit(&l, (x - 2, 300), 6),
        Some(PaneHit::Separator(0))
    );
    assert_eq!(
        PaneTree::hit(&l, (x + 2, 300), 6),
        Some(PaneHit::Separator(0))
    );
    assert_eq!(PaneTree::hit(&l, (x - 4, 300), 6), Some(PaneHit::Pane(A)));
    assert_eq!(PaneTree::hit(&l, (x + 4, 300), 6), Some(PaneHit::Pane(B)));
    assert_eq!(PaneTree::hit(&l, (x, 700), 6), None);
    assert_eq!(PaneTree::hit(&l, (-1, 300), 6), None);
}

#[test]
fn tiny_window_layout_never_panics() {
    for (cell, sep, grab) in [((10, 20), 1, 6), ((25, 50), 3, 15), ((0, 0), 1, 0)] {
        let big = rect(0, 0, 8000, 8000);
        let mut t = PaneTree::new(PaneId(0));
        for n in 1..MAX_PANES as u64 {
            let dir = if n % 2 == 0 {
                SplitDir::Down
            } else {
                SplitDir::Right
            };
            assert!(t.split(PaneId(n - 1), dir, PaneId(n), big, (10, 20)));
        }
        for area in [
            rect(0, 0, 0, 0),
            rect(5, 5, 1, 1),
            rect(0, 0, 30, 30),
            rect(0, 0, -5, -5),
        ] {
            let l = t.layout(area, sep);
            assert_eq!(l.panes.len(), MAX_PANES);
            for (_, r) in &l.panes {
                assert!(r.w >= 0 && r.h >= 0, "{r:?}");
            }
            for s in &l.separators {
                assert!(s.rect.w >= 0 && s.rect.h >= 0, "{s:?}");
            }
            for s in l.separators.clone() {
                t.drag(&s, 0, area, cell);
            }
            let _ = PaneTree::hit(&l, (0, 0), grab);
            let _ = PaneTree::neighbour(&l, PaneId(3), FocusDir::Left);
            assert!(!t.split(PaneId(0), SplitDir::Right, PaneId(50), area, cell));
        }
    }
}
