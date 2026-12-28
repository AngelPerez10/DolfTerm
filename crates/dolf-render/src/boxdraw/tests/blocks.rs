//! Blocks, quadrants and shades.

use super::{cols_covered, px, rows_covered};
use crate::boxdraw::*;

#[test]
fn full_block_covers_every_pixel() {
    for (w, h) in [(9, 19), (8, 17)] {
        let c = coverage('█', w, h).unwrap();
        assert_eq!(c.len(), (w * h) as usize);
        assert!(c.iter().all(|&v| v == 255));
    }
}

#[test]
fn upper_and_lower_halves_tile_without_overlap() {
    let (w, h) = (9, 19);
    let up = coverage('▀', w, h).unwrap();
    let lo = coverage('▄', w, h).unwrap();
    for y in 0..h {
        for x in 0..w {
            let sum = u32::from(px(&up, w, x, y)) + u32::from(px(&lo, w, x, y));
            assert_eq!(sum, 255, "pixel {x},{y}");
        }
    }
    assert_eq!(rows_covered(&up, w, h), (0..9).collect::<Vec<_>>());
}

#[test]
fn left_and_right_halves_tile_without_overlap() {
    let (w, h) = (9, 19);
    let l = coverage('▌', w, h).unwrap();
    let r = coverage('▐', w, h).unwrap();
    for y in 0..h {
        for x in 0..w {
            let sum = u32::from(px(&l, w, x, y)) + u32::from(px(&r, w, x, y));
            assert_eq!(sum, 255, "pixel {x},{y}");
        }
    }
    assert_eq!(cols_covered(&l, w, h), (0..4).collect::<Vec<_>>());
}

#[test]
fn eighths_grow_from_their_edges() {
    // Expected thickness of ▁..▇ (bottom) and ▏..▉ (left), in 1..=7 eighths, then ▔ and ▕.
    // Each is round(n * k / 8) with at least 1 px; ▄ and ▌ are the exact halves instead.
    // (w, h, ▁..▇ rows, ▏..▉ columns, ▔ rows, ▕ columns)
    type Case = (u32, u32, [u32; 7], [u32; 7], u32, u32);
    let cases: [Case; 3] = [
        (8, 16, [2, 4, 6, 8, 10, 12, 14], [1, 2, 3, 4, 5, 6, 7], 2, 1),
        // Odd size: rounding, and ▄ = h - h/2 = 10 and ▌ = w/2 = 4.
        (
            9,
            19,
            [2, 5, 7, 10, 12, 14, 17],
            [1, 2, 3, 4, 6, 7, 8],
            2,
            1,
        ),
        // Tiny: ▏ and ▕ round to 0 px at w = 3 and get the 1-px minimum.
        (3, 5, [1, 1, 2, 3, 3, 4, 4], [1, 1, 1, 1, 2, 2, 3], 1, 1),
    ];
    for (w, h, lower, left, top, right) in cases {
        let g = |ch| coverage(ch, w, h).unwrap();
        for (k, &e) in (1u32..).zip(lower.iter()) {
            let ch = char::from_u32(0x2580 + k).unwrap();
            assert_eq!(
                rows_covered(&g(ch), w, h),
                (h - e..h).collect::<Vec<_>>(),
                "{ch} {w}x{h}"
            );
        }
        for (k, &e) in (1u32..).zip(left.iter()) {
            let ch = char::from_u32(0x2590 - k).unwrap();
            assert_eq!(
                cols_covered(&g(ch), w, h),
                (0..e).collect::<Vec<_>>(),
                "{ch} {w}x{h}"
            );
        }
        assert_eq!(rows_covered(&g('▔'), w, h), (0..top).collect::<Vec<_>>());
        assert_eq!(
            cols_covered(&g('▕'), w, h),
            (w - right..w).collect::<Vec<_>>()
        );
        // Straight shapes are binary: no partial coverage anywhere.
        for ch in "▁▂▃▄▅▆▇▏▎▍▌▋▊▉▔▕".chars() {
            assert!(g(ch).iter().all(|&v| v == 0 || v == 255), "{ch} not binary");
        }
    }
}

#[test]
fn quadrants_match_their_names() {
    let (w, h) = (9, 19);
    // Quadrant cuts are x=4 and y=9; sample the centre of each quadrant.
    let quad = |ch: char| {
        let c = coverage(ch, w, h).unwrap();
        let at = |x, y| px(&c, w, x, y) == 255;
        // Each quadrant must be uniform.
        for (x0, x1, y0, y1) in [(0, 4, 0, 9), (4, 9, 0, 9), (0, 4, 9, 19), (4, 9, 9, 19)] {
            let v = at(x0, y0);
            for y in y0..y1 {
                for x in x0..x1 {
                    assert_eq!(at(x, y), v, "{ch} not uniform at {x},{y}");
                }
            }
        }
        [at(0, 0), at(8, 0), at(0, 18), at(8, 18)]
    };
    // [top-left, top-right, bottom-left, bottom-right], from the Unicode names.
    let expected = [
        ('▖', [false, false, true, false]),
        ('▗', [false, false, false, true]),
        ('▘', [true, false, false, false]),
        ('▙', [true, false, true, true]),
        ('▚', [true, false, false, true]),
        ('▛', [true, true, true, false]),
        ('▜', [true, true, false, true]),
        ('▝', [false, true, false, false]),
        ('▞', [false, true, true, false]),
        ('▟', [false, true, true, true]),
    ];
    for (ch, mask) in expected {
        assert_eq!(quad(ch), mask, "{ch}");
    }
}

#[test]
fn shades_are_uniform() {
    for (ch, v) in [('░', 64), ('▒', 128), ('▓', 191)] {
        assert!(coverage(ch, 9, 19).unwrap().iter().all(|&p| p == v));
    }
}

#[test]
fn claude_mascot_rows_tile() {
    let (w, h) = (9, 19);
    let hh = h / 2;
    // For each pair of neighbours: whether the shared edge is solid in the (top, bottom)
    // half. A false half is a hole the quadrant shapes really have (e.g. under ▝▜).
    let rows: [(&str, &[(bool, bool)]); 3] = [
        ("▐▛███▜▌", &[(true, true); 6]),
        (
            "▝▜█████▛▘",
            &[
                (true, false),
                (true, true),
                (true, true),
                (true, true),
                (true, true),
                (true, true),
                (true, true),
                (true, false),
            ],
        ),
        // The mascot's feet "▘▘ ▝▝", without the space (it is not a box glyph).
        ("▘▘▝▝", &[(true, false), (false, false), (true, false)]),
    ];
    for (row, seams) in rows {
        let cells: Vec<Vec<u8>> = row.chars().map(|ch| coverage(ch, w, h).unwrap()).collect();
        assert_eq!(cells.len() - 1, seams.len(), "{row}");
        for (pair, &(top, bottom)) in cells.windows(2).zip(seams) {
            let (a, b) = (&pair[0], &pair[1]);
            for y in 0..h {
                let solid = px(a, w, w - 1, y) == 255 || px(b, w, 0, y) == 255;
                let want = if y < hh { top } else { bottom };
                assert_eq!(solid, want, "seam at row {y} in {row}");
            }
        }
    }
}
