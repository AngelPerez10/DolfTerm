//! Lines, corners and dashes.

use super::{cols_covered, px, rows_covered};
use crate::boxdraw::lines::{dash_runs, thickness};
use crate::boxdraw::*;

// ---- Box drawing (U+2500..U+257F) ----

/// Rows where column `x` has any coverage.
fn rows_touched_at(c: &[u8], w: u32, h: u32, x: u32) -> Vec<u32> {
    (0..h).filter(|&y| px(c, w, x, y) > 0).collect()
}

/// Columns where row `y` has any coverage.
fn cols_touched_at(c: &[u8], w: u32, y: u32) -> Vec<u32> {
    (0..w).filter(|&x| px(c, w, x, y) > 0).collect()
}

/// Runs `start..end` of covered (255) pixels along `values`.
fn runs(values: impl Iterator<Item = u8>) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut start = None;
    let mut i = 0;
    for v in values {
        match (v == 255, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(s) = start {
        out.push((s, i));
    }
    out
}

#[test]
fn horizontal_line_spans_the_width_centered() {
    let (w, h) = (9, 19);
    let c = coverage('─', w, h).unwrap();
    // t = 1, row (19 - 1) / 2.
    assert_eq!(rows_covered(&c, w, h), vec![9]);
    assert_eq!(c.iter().filter(|&&v| v != 0).count(), w as usize);
}

#[test]
fn vertical_line_spans_the_height_centered() {
    let (w, h) = (9, 19);
    let c = coverage('│', w, h).unwrap();
    assert_eq!(cols_covered(&c, w, h), vec![4]);
    assert_eq!(c.iter().filter(|&&v| v != 0).count(), h as usize);
}

#[test]
fn heavy_lines_are_thicker() {
    let (w, h) = (16, 32);
    // t = (16 + 4) / 8 = 2, T = 4.
    let g = |ch| coverage(ch, w, h).unwrap();
    assert_eq!(rows_covered(&g('─'), w, h), vec![15, 16]);
    assert_eq!(rows_covered(&g('━'), w, h), (14..18).collect::<Vec<_>>());
    assert_eq!(cols_covered(&g('┃'), w, h), (6..10).collect::<Vec<_>>());
    assert_eq!(g('━').iter().filter(|&&v| v != 0).count(), 4 * w as usize);
}

#[test]
fn cross_has_no_gap() {
    for (w, h) in [(9, 19), (16, 32), (8, 17)] {
        let g = |ch| coverage(ch, w, h).unwrap();
        for (cross, hline, vline) in [
            ('┼', '─', '│'),
            ('╋', '━', '┃'),
            ('┿', '━', '│'),
            ('╂', '─', '┃'),
        ] {
            let c = g(cross);
            assert_eq!(
                rows_covered(&c, w, h),
                rows_covered(&g(hline), w, h),
                "{cross}"
            );
            assert_eq!(
                cols_covered(&c, w, h),
                cols_covered(&g(vline), w, h),
                "{cross}"
            );
        }
    }
}

#[test]
fn half_lines_stop_at_the_centre() {
    let (w, h) = (9, 19);
    let g = |ch| coverage(ch, w, h).unwrap();
    assert_eq!(cols_touched_at(&g('╴'), w, 9), (0..5).collect::<Vec<_>>());
    assert_eq!(cols_touched_at(&g('╶'), w, 9), (4..9).collect::<Vec<_>>());
    assert_eq!(
        rows_touched_at(&g('╵'), w, h, 4),
        (0..10).collect::<Vec<_>>()
    );
    assert_eq!(
        rows_touched_at(&g('╷'), w, h, 4),
        (9..19).collect::<Vec<_>>()
    );
    // ╼: light left (row 9) meets heavy right (rows 8..10) and together they span the cell.
    let c = g('╼');
    assert_eq!(rows_covered(&c, w, h), vec![9]);
    assert_eq!(cols_touched_at(&c, w, 8), (3..9).collect::<Vec<_>>());
    // ┍: heavy right arm, light down arm, joined without a stub on the left.
    let c = g('┍');
    assert_eq!(cols_touched_at(&c, w, 8), (4..9).collect::<Vec<_>>());
    assert_eq!(rows_touched_at(&c, w, h, 4), (8..19).collect::<Vec<_>>());
}

#[test]
fn rounded_corner_meets_its_neighbours() {
    // (arc, arm goes right, arm goes down)
    let arcs = [
        ('╭', true, true),
        ('╮', false, true),
        ('╯', false, false),
        ('╰', true, false),
    ];
    for (w, h) in [(9, 19), (8, 16), (12, 24), (16, 32), (7, 15)] {
        let line_rows = rows_covered(&coverage('─', w, h).unwrap(), w, h);
        let line_cols = cols_covered(&coverage('│', w, h).unwrap(), w, h);
        for (arc, right, down) in arcs {
            let c = coverage(arc, w, h).unwrap();
            let edge_x = if right { w - 1 } else { 0 };
            let edge_y = if down { h - 1 } else { 0 };
            assert_eq!(
                rows_touched_at(&c, w, h, edge_x),
                line_rows,
                "{arc} {w}x{h}"
            );
            assert_eq!(cols_touched_at(&c, w, edge_y), line_cols, "{arc} {w}x{h}");
            for &y in &line_rows {
                assert!(px(&c, w, edge_x, y) >= 128, "{arc} {w}x{h} row {y}");
            }
            for &x in &line_cols {
                assert!(px(&c, w, x, edge_y) >= 128, "{arc} {w}x{h} col {x}");
            }
            // The corner the arc turns away from, and the one it cuts, stay empty.
            assert_eq!(
                px(&c, w, w - 1 - edge_x, h - 1 - edge_y),
                0,
                "{arc} {w}x{h}"
            );
            assert_eq!(px(&c, w, edge_x, edge_y), 0, "{arc} {w}x{h}");
        }
    }
}

#[test]
fn claude_input_box_tiles() {
    for (w, h) in [(9, 19), (12, 24)] {
        let line_rows = rows_covered(&coverage('─', w, h).unwrap(), w, h);
        let line_cols = cols_covered(&coverage('│', w, h).unwrap(), w, h);
        let grid: Vec<Vec<Option<Vec<u8>>>> = ["╭──╮", "│  │", "╰──╯"]
            .iter()
            .map(|row| row.chars().map(|ch| coverage(ch, w, h)).collect())
            .collect();
        let mut joins = 0;
        // Side by side: only the top and bottom rows connect.
        for row in [&grid[0], &grid[2]] {
            for pair in row.windows(2) {
                let (a, b) = (pair[0].as_ref().unwrap(), pair[1].as_ref().unwrap());
                for &y in &line_rows {
                    assert!(px(a, w, w - 1, y) >= 128 && px(b, w, 0, y) >= 128);
                }
                joins += 1;
            }
        }
        // Stacked: the side columns connect through the middle row.
        for col in [0, 3] {
            for r in 0..2 {
                let a = grid[r][col].as_ref().unwrap();
                let b = grid[r + 1][col].as_ref().unwrap();
                for &x in &line_cols {
                    assert!(px(a, w, x, h - 1) >= 128 && px(b, w, x, 0) >= 128);
                }
                joins += 1;
            }
        }
        assert_eq!(joins, 10);
    }
}

#[test]
fn double_lines_have_two_strokes() {
    let (w, h) = (9, 19);
    let c = coverage('═', w, h).unwrap();
    assert_eq!(rows_covered(&c, w, h), vec![8, 10]);
    assert_eq!(c.iter().filter(|&&v| v != 0).count(), 2 * w as usize);
    assert_eq!(
        cols_covered(&coverage('║', w, h).unwrap(), w, h),
        vec![3, 5]
    );
    // t = 2: strokes of 2 px with a 2-px gap, centred.
    let (w, h) = (16, 32);
    let c = coverage('═', w, h).unwrap();
    assert_eq!(rows_covered(&c, w, h), vec![13, 14, 17, 18]);
}

#[test]
fn double_junctions_are_trimmed() {
    let (w, h) = (9, 19);
    let g = |ch| coverage(ch, w, h).unwrap();
    // Strokes: rows 8 and 10, columns 3 and 5.
    // ╔: the outer stroke turns at (3, 8), the inner one at (5, 10).
    let mut want = vec![0u8; (w * h) as usize];
    let mut set = |x: u32, y: u32| want[(y * w + x) as usize] = 255;
    (3..9).for_each(|x| set(x, 8));
    (5..9).for_each(|x| set(x, 10));
    (8..19).for_each(|y| set(3, y));
    (10..19).for_each(|y| set(5, y));
    assert!(g('╔') == want, "╔ is not a nested double corner");
    // ╬: four inner corners, nothing crosses the middle row or column.
    let c = g('╬');
    assert_eq!(cols_touched_at(&c, w, 9), Vec::<u32>::new());
    assert_eq!(rows_touched_at(&c, w, h, 4), Vec::<u32>::new());
    for (x, y) in [(3, 8), (5, 8), (3, 10), (5, 10)] {
        assert_eq!(px(&c, w, x, y), 255);
    }
    // ╠: the left stroke runs through, the right one breaks for the horizontal pair.
    let c = g('╠');
    assert!(cols_covered(&c, w, h).contains(&3));
    assert_eq!(cols_touched_at(&c, w, 9), vec![3]);
    assert_eq!(cols_touched_at(&c, w, 8), vec![3, 5, 6, 7, 8]);
    // ╤: the single line hangs from the lower stroke.
    let c = g('╤');
    assert_eq!(rows_covered(&c, w, h), vec![8, 10]);
    assert_eq!(
        rows_touched_at(&c, w, h, 4),
        (8..19).filter(|&y| y != 9).collect::<Vec<_>>()
    );
    // ╪: the single line crosses both strokes.
    let c = g('╪');
    assert_eq!(cols_covered(&c, w, h), vec![4]);
    assert_eq!(rows_covered(&c, w, h), vec![8, 10]);
    // ╟: the single line starts at the right stroke.
    assert_eq!(cols_touched_at(&g('╟'), w, 9), vec![3, 5, 6, 7, 8]);
    // ╒: both strokes start at the single line, which reaches the upper stroke.
    let c = g('╒');
    assert_eq!(cols_touched_at(&c, w, 8), (4..9).collect::<Vec<_>>());
    assert_eq!(cols_touched_at(&c, w, 10), (4..9).collect::<Vec<_>>());
    assert_eq!(rows_touched_at(&c, w, h, 4), (8..19).collect::<Vec<_>>());
}

#[test]
fn dashes_have_gaps_inside_the_cell() {
    let (w, h) = (12, 24);
    // (char, dashes, horizontal)
    for (ch, n, horizontal) in [
        ('┄', 3, true),
        ('┅', 3, true),
        ('┆', 3, false),
        ('┇', 3, false),
        ('┈', 4, true),
        ('┉', 4, true),
        ('┊', 4, false),
        ('┋', 4, false),
        ('╌', 2, true),
        ('╍', 2, true),
        ('╎', 2, false),
        ('╏', 2, false),
    ] {
        let c = coverage(ch, w, h).unwrap();
        let solid = if horizontal { '─' } else { '│' };
        // The heavy variants are the odd code points.
        let heavy = ch as u32 % 2 == 1;
        let band = if horizontal {
            rows_covered(
                &coverage(if heavy { '━' } else { solid }, w, h).unwrap(),
                w,
                h,
            )
        } else {
            cols_covered(
                &coverage(if heavy { '┃' } else { solid }, w, h).unwrap(),
                w,
                h,
            )
        };
        let len = if horizontal { w } else { h };
        for &b in &band {
            let line: Vec<u8> = (0..len)
                .map(|i| {
                    if horizontal {
                        px(&c, w, i, b)
                    } else {
                        px(&c, w, b, i)
                    }
                })
                .collect();
            let r = runs(line.iter().copied());
            assert_eq!(r.len(), n, "{ch}");
            let gaps: Vec<u32> = r.windows(2).map(|p| p[1].0 - p[0].1).collect();
            assert!(gaps.iter().all(|&g| g == gaps[0]), "{ch} gaps {gaps:?}");
            // The cell starts with half a gap and ends with the rest, so the gap across
            // the cell boundary matches the inner gaps.
            assert_eq!(r[0].0, gaps[0] / 2, "{ch}");
            assert!(r[n - 1].1 < len, "{ch} touches the cell edge");
            assert_eq!(len - r[n - 1].1 + r[0].0, gaps[0], "{ch}");
            if ch == '┄' {
                // 12 px: gaps of 2, dashes of 2, first column 1, last column 10.
                assert_eq!(r, vec![(1, 3), (5, 7), (9, 11)]);
            }
        }
        let outside = c.iter().filter(|&&v| v != 0).count();
        let inside: usize = band.len() * {
            let b = band[0];
            (0..len)
                .filter(|&i| {
                    (if horizontal {
                        px(&c, w, i, b)
                    } else {
                        px(&c, w, b, i)
                    }) != 0
                })
                .count()
        };
        assert_eq!(outside, inside, "{ch} draws outside its band");
    }
}

#[test]
fn leftover_dash_pixels_are_spread() {
    // 9 px, 4 dashes, 1-px gaps: 5 dash pixels, so one dash is longer, and not the first.
    assert_eq!(dash_runs(9, 4), vec![(0, 1), (2, 4), (5, 6), (7, 8)]);
    // 3 dashes with 2 pixels left over: the outer two are longer, symmetrically.
    assert_eq!(dash_runs(11, 3), vec![(0, 3), (4, 6), (7, 10)]);
    for n in 4..=48 {
        for count in 2..=4 {
            let r = dash_runs(n, count);
            if r.len() == 1 {
                continue;
            }
            let lens: Vec<u32> = r.iter().map(|&(a, b)| b - a).collect();
            let (min, max) = (*lens.iter().min().unwrap(), *lens.iter().max().unwrap());
            assert!(max - min <= 1, "{n} px, {count} dashes: {lens:?}");
            // Never all the longer dashes first, when some are shorter (two dashes with one
            // pixel left over cannot be symmetric).
            let long = lens.iter().filter(|&&l| l == max).count();
            if min < max && count > 2 {
                assert!(lens[..long].contains(&min), "{n}/{count}: {lens:?}");
            }
            // Equal gaps, across the cell boundary too.
            let gaps: Vec<u32> = r.windows(2).map(|p| p[1].0 - p[0].1).collect();
            assert!(gaps.iter().all(|&g| g == gaps[0]), "{n}/{count}: {gaps:?}");
            assert_eq!(n - r[r.len() - 1].1 + r[0].0, gaps[0], "{n}/{count}");
        }
    }
}

/// Weight of the arm that leaves the cell on `side` (0 left, 1 right, 2 up, 3 down), read
/// from the pixels: the first line of pixels with coverage, within a quarter of the cell
/// from that edge, classified by its runs (`.` none, `l` one light run, `h` one heavy run,
/// `d` two light runs).
fn drawn_arm(c: &[u8], w: u32, h: u32, side: usize) -> char {
    let (light, heavy) = thickness(w);
    let (depth, across) = if side < 2 { (w / 4, h) } else { (h / 4, w) };
    for inset in 0..depth {
        let at = |pos: u32| match side {
            0 => px(c, w, inset, pos),
            1 => px(c, w, w - 1 - inset, pos),
            2 => px(c, w, pos, inset),
            _ => px(c, w, pos, h - 1 - inset),
        };
        let found = runs((0..across).map(|pos| if at(pos) >= 128 { 255 } else { 0 }));
        if found.is_empty() {
            continue;
        }
        let lens: Vec<u32> = found.iter().map(|&(start, end)| end - start).collect();
        return match lens.as_slice() {
            [len] if *len == light => 'l',
            [len] if *len == heavy => 'h',
            [first, second] if *first == light && *second == light => 'd',
            _ => '?',
        };
    }
    '.'
}

#[test]
fn drawn_arms_match_the_unicode_names() {
    // `[left, right, up, down]` of every box-drawing character, from its Unicode name
    // (`.` none, `l` light or single, `h` heavy, `d` double), checked against the pixels
    // at each edge. The diagonals have no arms and are left out.
    let expected = [
        "─ll.. ━hh.. │..ll ┃..hh ┄ll.. ┅hh.. ┆..ll ┇..hh",
        "┈ll.. ┉hh.. ┊..ll ┋..hh ┌.l.l ┍.h.l ┎.l.h ┏.h.h",
        "┐l..l ┑h..l ┒l..h ┓h..h └.ll. ┕.hl. ┖.lh. ┗.hh.",
        "┘l.l. ┙h.l. ┚l.h. ┛h.h. ├.lll ┝.hll ┞.lhl ┟.llh",
        "┠.lhh ┡.hhl ┢.hlh ┣.hhh ┤l.ll ┥h.ll ┦l.hl ┧l.lh",
        "┨l.hh ┩h.hl ┪h.lh ┫h.hh ┬ll.l ┭hl.l ┮lh.l ┯hh.l",
        "┰ll.h ┱hl.h ┲lh.h ┳hh.h ┴lll. ┵hll. ┶lhl. ┷hhl.",
        "┸llh. ┹hlh. ┺lhh. ┻hhh. ┼llll ┽hlll ┾lhll ┿hhll",
        "╀llhl ╁lllh ╂llhh ╃hlhl ╄lhhl ╅hllh ╆lhlh ╇hhhl",
        "╈hhlh ╉hlhh ╊lhhh ╋hhhh ╌ll.. ╍hh.. ╎..ll ╏..hh",
        "═dd.. ║..dd ╒.d.l ╓.l.d ╔.d.d ╕d..l ╖l..d ╗d..d",
        "╘.dl. ╙.ld. ╚.dd. ╛d.l. ╜l.d. ╝d.d. ╞.dll ╟.ldd",
        "╠.ddd ╡d.ll ╢l.dd ╣d.dd ╤dd.l ╥ll.d ╦dd.d ╧ddl.",
        "╨lld. ╩ddd. ╪ddll ╫lldd ╬dddd ╭.l.l ╮l..l ╯l.l.",
        "╰.ll. ╴l... ╵..l. ╶.l.. ╷...l",
        "╸h... ╹..h. ╺.h.. ╻...h ╼lh.. ╽..lh ╾hl.. ╿..hl",
    ];
    // t = 2, T = 4: the three weights and the double line have distinct runs.
    let (w, h) = (16, 32);
    let mut seen = 0;
    for entry in expected.iter().flat_map(|row| row.split(' ')) {
        let mut chars = entry.chars();
        let ch = chars.next().unwrap();
        let want: String = chars.collect();
        let c = coverage(ch, w, h).unwrap();
        let got: String = (0..4).map(|side| drawn_arm(&c, w, h, side)).collect();
        assert_eq!(got, want, "{ch} (U+{:04X})", ch as u32);
        seen += 1;
    }
    assert_eq!(seen, 128 - 3);
}

#[test]
fn diagonals_join_corner_to_corner() {
    let (w, h) = (9, 19);
    let up = coverage('╱', w, h).unwrap();
    let down = coverage('╲', w, h).unwrap();
    let cross = coverage('╳', w, h).unwrap();
    assert!(px(&up, w, w - 1, 0) > 0 && px(&up, w, 0, h - 1) > 0);
    assert!(px(&up, w, 0, 0) == 0 && px(&up, w, w - 1, h - 1) == 0);
    assert!(px(&down, w, 0, 0) > 0 && px(&down, w, w - 1, h - 1) > 0);
    assert!(px(&down, w, w - 1, 0) == 0 && px(&down, w, 0, h - 1) == 0);
    for y in 0..h {
        // Each row of a diagonal is a thin run near the line.
        assert!(cols_touched_at(&up, w, y).len() <= 3, "row {y}");
        for x in 0..w {
            let rising = px(&up, w, x, y);
            let mirrored = px(&down, w, w - 1 - x, y);
            assert!(
                rising.abs_diff(mirrored) <= 16,
                "╱ and ╲ are not mirrors at {x},{y}"
            );
            // ╳ is the union of both, sample by sample.
            let (both, falling) = (px(&cross, w, x, y), px(&down, w, x, y));
            assert!(both >= rising.max(falling));
            assert!(u32::from(both) <= u32::from(rising) + u32::from(falling));
        }
    }
}
