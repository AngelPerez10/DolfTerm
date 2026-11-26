//! Hand-drawn rasteriser for the block elements (U+2580..U+259F).
//!
//! The font's own outlines leave seams between neighbouring cells, so these glyphs are drawn on
//! the CPU as exact pixel rectangles. Coverage is returned row by row, one byte per pixel.
//! The box-drawing range (U+2500..U+257F) is claimed by [`is_box_glyph`] but has no shape yet.

/// First code point handled by this module (box drawing).
const FIRST: u32 = 0x2500;
/// Last code point handled by this module (block elements).
const LAST: u32 = 0x259F;

/// Quadrant bits.
const TL: u8 = 1;
const TR: u8 = 2;
const BL: u8 = 4;
const BR: u8 = 8;

/// Whether `ch` belongs to the box-drawing and block-element ranges.
pub(crate) fn is_box_glyph(ch: char) -> bool {
    (FIRST..=LAST).contains(&(ch as u32))
}

/// `k` eighths of `n` pixels, rounded, with a minimum of one pixel when `k > 0` and `n > 0`.
fn eighths(n: u32, k: u32) -> u32 {
    if k == 0 || n == 0 {
        return 0;
    }
    // u64 so that no cell size can overflow the product.
    let e = (u64::from(n) * u64::from(k) + 4) / 8;
    u32::try_from(e).unwrap_or(n).clamp(1, n)
}

/// A pixel rectangle `x0..x1` by `y0..y1`.
#[derive(Clone, Copy)]
struct Rect {
    x0: u32,
    x1: u32,
    y0: u32,
    y1: u32,
}

/// Rectangles covering the glyph at full intensity, plus a uniform shade (0 when unused).
fn shape(code: u32, w: u32, h: u32) -> (Vec<Rect>, u8) {
    let (hw, hh) = (w / 2, h / 2);
    let full = Rect {
        x0: 0,
        x1: w,
        y0: 0,
        y1: h,
    };
    let one = |r: Rect| (vec![r], 0);
    match code {
        0x2580 => one(Rect { y1: hh, ..full }),
        // Lower half is the exact complement of the upper half, whatever the parity.
        0x2584 => one(Rect { y0: hh, ..full }),
        0x2581..=0x2587 => {
            let e = eighths(h, code - 0x2580);
            one(Rect { y0: h - e, ..full })
        }
        0x2588 => one(full),
        // Left half is the exact complement of the right half.
        0x258C => one(Rect { x1: hw, ..full }),
        0x2589..=0x258F => {
            let e = eighths(w, 0x2590 - code);
            one(Rect { x1: e, ..full })
        }
        0x2590 => one(Rect { x0: hw, ..full }),
        0x2591 => (Vec::new(), 64),
        0x2592 => (Vec::new(), 128),
        0x2593 => (Vec::new(), 191),
        0x2594 => one(Rect {
            y1: eighths(h, 1),
            ..full
        }),
        0x2595 => one(Rect {
            x0: w - eighths(w, 1),
            ..full
        }),
        0x2596..=0x259F => {
            let mask = match code {
                0x2596 => BL,
                0x2597 => BR,
                0x2598 => TL,
                0x2599 => TL | BL | BR,
                0x259A => TL | BR,
                0x259B => TL | TR | BL,
                0x259C => TL | TR | BR,
                0x259D => TR,
                0x259E => TR | BL,
                _ => TR | BL | BR,
            };
            let quads = [
                (
                    TL,
                    Rect {
                        x1: hw,
                        y1: hh,
                        ..full
                    },
                ),
                (
                    TR,
                    Rect {
                        x0: hw,
                        y1: hh,
                        ..full
                    },
                ),
                (
                    BL,
                    Rect {
                        x1: hw,
                        y0: hh,
                        ..full
                    },
                ),
                (
                    BR,
                    Rect {
                        x0: hw,
                        y0: hh,
                        ..full
                    },
                ),
            ];
            let rects = quads
                .into_iter()
                .filter(|(bit, _)| mask & bit != 0)
                .map(|(_, r)| r)
                .collect();
            (rects, 0)
        }
        _ => (Vec::new(), 0),
    }
}

/// Coverage of `ch` for a `width` by `height` cell, row by row (`width * height` bytes).
///
/// `None` when `ch` is not a box glyph, the cell is empty or too large to address, or the
/// glyph has no hand-drawn shape yet (the box-drawing range until it is implemented).
// Only the tests call this until the renderer uses it (Task 3 removes the attribute).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn coverage(ch: char, width: u32, height: u32) -> Option<Vec<u8>> {
    if !is_box_glyph(ch) || width == 0 || height == 0 {
        return None;
    }
    let len = usize::try_from(width.checked_mul(height)?).ok()?;
    let code = ch as u32;
    if code < 0x2580 {
        return None;
    }
    let (rects, shade) = shape(code, width, height);
    let mut out = vec![shade; len];
    for r in rects {
        for y in r.y0..r.y1 {
            let row = y as usize * width as usize;
            out[row + r.x0 as usize..row + r.x1 as usize].fill(255);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(c: &[u8], w: u32, x: u32, y: u32) -> u8 {
        c[(y * w + x) as usize]
    }

    fn rows_covered(c: &[u8], w: u32, h: u32) -> Vec<u32> {
        (0..h)
            .filter(|&y| (0..w).all(|x| px(c, w, x, y) == 255))
            .collect()
    }

    fn cols_covered(c: &[u8], w: u32, h: u32) -> Vec<u32> {
        (0..w)
            .filter(|&x| (0..h).all(|y| px(c, w, x, y) == 255))
            .collect()
    }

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

    #[test]
    fn tiny_and_degenerate_cells_never_panic() {
        for code in 0x2580u32..=0x259F {
            let ch = char::from_u32(code).unwrap();
            for (w, h) in [(1, 1), (1, 2), (2, 1), (3, 5), (4, 8)] {
                assert_eq!(coverage(ch, w, h).unwrap().len(), (w * h) as usize);
            }
            assert!(coverage(ch, 0, 5).is_none());
            assert!(coverage(ch, 5, 0).is_none());
            // A cell whose pixel count does not fit in u32 is refused, not a panic.
            assert!(coverage(ch, 70_000, 70_000).is_none());
        }
        // No overflow in the eighths product either.
        assert_eq!(eighths(u32::MAX, 8), u32::MAX);
        assert_eq!(eighths(u32::MAX, 4), 1 << 31);
    }

    #[test]
    fn non_box_chars_are_none() {
        for ch in ['a', '\u{24FF}', '\u{25A0}'] {
            assert!(coverage(ch, 9, 19).is_none());
            assert!(!is_box_glyph(ch));
        }
        assert!(is_box_glyph('\u{2500}') && is_box_glyph('\u{259F}'));
    }
}
