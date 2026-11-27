//! Hand-drawn rasteriser for box drawing (U+2500..U+257F) and block elements (U+2580..U+259F).
//!
//! The font's own outlines leave seams between neighbouring cells, so these glyphs are drawn on
//! the CPU. Coverage is returned row by row, one byte per pixel. Straight shapes (blocks,
//! quadrants, light/heavy/double/dashed lines) are whole-pixel rectangles at 0 or 255; rounded
//! corners and diagonals are antialiased with 4x4 supersampling.
//!
//! Lines are `t = max(1, (w + 4) / 8)` pixels thick (light) or `max(t + 1, 2t)` (heavy), centred
//! at `(n - thickness) / 2` on both axes; a double line is two light strokes with a `t`-pixel
//! gap, centred as a whole. The formulas depend only on the cell size, so arms of neighbouring
//! cells line up exactly.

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

/// Rectangles covering the block element at full intensity, plus a uniform shade (0 when
/// unused).
fn block_shape(code: u32, w: u32, h: u32) -> (Vec<Rect>, u8) {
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

/// Weight of one arm of a box-drawing character.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Line {
    None,
    Light,
    Heavy,
    Double,
}

/// Arms of U+2500..U+257F as `[left, right, up, down]`, read from the Unicode names:
/// `.` none, `l` light (or "single"), `h` heavy, `d` double. Dashes, arcs and diagonals use
/// their own shapes; their rows still record the direction and weight.
const ARMS: [&[u8; 4]; 128] = [
    // 2500 ─ ━ │ ┃ ┄ ┅ ┆ ┇
    b"ll..", b"hh..", b"..ll", b"..hh", b"ll..", b"hh..", b"..ll", b"..hh",
    // 2508 ┈ ┉ ┊ ┋ ┌ ┍ ┎ ┏
    b"ll..", b"hh..", b"..ll", b"..hh", b".l.l", b".h.l", b".l.h", b".h.h",
    // 2510 ┐ ┑ ┒ ┓ └ ┕ ┖ ┗
    b"l..l", b"h..l", b"l..h", b"h..h", b".ll.", b".hl.", b".lh.", b".hh.",
    // 2518 ┘ ┙ ┚ ┛ ├ ┝ ┞ ┟
    b"l.l.", b"h.l.", b"l.h.", b"h.h.", b".lll", b".hll", b".lhl", b".llh",
    // 2520 ┠ ┡ ┢ ┣ ┤ ┥ ┦ ┧
    b".lhh", b".hhl", b".hlh", b".hhh", b"l.ll", b"h.ll", b"l.hl", b"l.lh",
    // 2528 ┨ ┩ ┪ ┫ ┬ ┭ ┮ ┯
    b"l.hh", b"h.hl", b"h.lh", b"h.hh", b"ll.l", b"hl.l", b"lh.l", b"hh.l",
    // 2530 ┰ ┱ ┲ ┳ ┴ ┵ ┶ ┷
    b"ll.h", b"hl.h", b"lh.h", b"hh.h", b"lll.", b"hll.", b"lhl.", b"hhl.",
    // 2538 ┸ ┹ ┺ ┻ ┼ ┽ ┾ ┿
    b"llh.", b"hlh.", b"lhh.", b"hhh.", b"llll", b"hlll", b"lhll", b"hhll",
    // 2540 ╀ ╁ ╂ ╃ ╄ ╅ ╆ ╇
    b"llhl", b"lllh", b"llhh", b"hlhl", b"lhhl", b"hllh", b"lhlh", b"hhhl",
    // 2548 ╈ ╉ ╊ ╋ ╌ ╍ ╎ ╏
    b"hhlh", b"hlhh", b"lhhh", b"hhhh", b"ll..", b"hh..", b"..ll", b"..hh",
    // 2550 ═ ║ ╒ ╓ ╔ ╕ ╖ ╗
    b"dd..", b"..dd", b".d.l", b".l.d", b".d.d", b"d..l", b"l..d", b"d..d",
    // 2558 ╘ ╙ ╚ ╛ ╜ ╝ ╞ ╟
    b".dl.", b".ld.", b".dd.", b"d.l.", b"l.d.", b"d.d.", b".dll", b".ldd",
    // 2560 ╠ ╡ ╢ ╣ ╤ ╥ ╦ ╧
    b".ddd", b"d.ll", b"l.dd", b"d.dd", b"dd.l", b"ll.d", b"dd.d", b"ddl.",
    // 2568 ╨ ╩ ╪ ╫ ╬ ╭ ╮ ╯
    b"lld.", b"ddd.", b"ddll", b"lldd", b"dddd", b".l.l", b"l..l", b"l.l.",
    // 2570 ╰ ╱ ╲ ╳ ╴ ╵ ╶ ╷
    b".ll.", b"....", b"....", b"....", b"l...", b"..l.", b".l..", b"...l",
    // 2578 ╸ ╹ ╺ ╻ ╼ ╽ ╾ ╿
    b"h...", b"..h.", b".h..", b"...h", b"lh..", b"..lh", b"hl..", b"..hl",
];

/// Arms of the box-drawing character `code` (U+2500..U+257F).
fn arms(code: u32) -> [Line; 4] {
    let row = ARMS[(code - FIRST) as usize];
    row.map(|b| match b {
        b'l' => Line::Light,
        b'h' => Line::Heavy,
        b'd' => Line::Double,
        _ => Line::None,
    })
}

/// Light and heavy line thickness for a cell `w` pixels wide. Every cell of the grid has the
/// same width, so neighbouring arms always line up.
fn thickness(w: u32) -> (u32, u32) {
    let light = (w.saturating_add(4) / 8).max(1);
    (light, (light + 1).max(2 * light))
}

/// A band of `thk` pixels (at most `n`) centred in `0..n`, rounding towards 0.
fn band(n: u32, thk: u32) -> (u32, u32) {
    let thk = thk.min(n);
    let start = (n - thk) / 2;
    (start, start + thk)
}

/// The two strokes of a double line in `0..n`: two `t`-pixel bands with a `t`-pixel gap,
/// centred as a whole. Clipped to `0..n` in cells too small to hold them.
fn double_band(n: u32, t: u32) -> ((u32, u32), (u32, u32)) {
    let start = n.saturating_sub(3 * t) / 2;
    let at = |a: u32, b: u32| ((start + a).min(n), (start + b).min(n));
    (at(0, t), at(2 * t, 3 * t))
}

fn rect((x0, x1): (u32, u32), (y0, y1): (u32, u32)) -> Rect {
    Rect { x0, x1, y0, y1 }
}

/// Light and heavy lines: one rectangle per arm. An arm runs from its cell edge across the
/// perpendicular centre band, so that crosses and tees have no gap.
fn arm_rects(arms: [Line; 4], w: u32, h: u32) -> Vec<Rect> {
    let (light, heavy) = thickness(w);
    let [left, right, up, down] = arms.map(|arm| match arm {
        Line::Light => light,
        Line::Heavy => heavy,
        _ => 0,
    });
    // The band an arm has to cross: the thickest perpendicular arm, or its own axis when
    // there is none (half lines stop at the centre).
    let across_v = if up.max(down) > 0 {
        up.max(down)
    } else {
        left.max(right)
    };
    let across_h = if left.max(right) > 0 {
        left.max(right)
    } else {
        up.max(down)
    };
    let (v0, v1) = band(w, across_v);
    let (h0, h1) = band(h, across_h);
    let mut out = Vec::new();
    if left > 0 {
        out.push(rect((0, v1), band(h, left)));
    }
    if right > 0 {
        out.push(rect((v0, w), band(h, right)));
    }
    if up > 0 {
        out.push(rect(band(w, up), (0, h1)));
    }
    if down > 0 {
        out.push(rect(band(w, down), (h0, h)));
    }
    out
}

/// Whether each stroke of an arm stops at the near perpendicular stroke (`true`) or runs to
/// the far one (`false`). The two strokes are the ones beside `side_a` and `side_b`.
///
/// A double stroke stops at the near stroke when there is an arm on its side: that is the
/// inner path of a corner, tee or cross. Otherwise it runs to the far stroke, which is the
/// outer path of a corner or, with the opposite arm, a straight line. A single arm runs to the
/// far stroke (so it crosses the double line when its opposite arm exists) and only stops at
/// the near one when it has no opposite and both sides are taken: the stem of `╤` or `╟`.
fn trims(arm: Line, opposite: bool, side_a: bool, side_b: bool) -> (bool, bool) {
    if arm == Line::Double {
        (side_a, side_b)
    } else {
        let near = !opposite && side_a && side_b;
        (near, near)
    }
}

/// Double lines (U+2550..U+256C), and the single lines that join them.
///
/// Within this range an axis is either all double or all single, so each axis has two stroke
/// positions (the same band twice for a single axis). Each arm's strokes are cut at the near
/// or far perpendicular stroke, see [`trims`], so `╔` is a nested corner and `╬` is four.
fn double_rects(arms: [Line; 4], w: u32, h: u32) -> Vec<Rect> {
    let (light, _) = thickness(w);
    let [left, right, up, down] = arms.map(|arm| arm != Line::None);
    let strokes = |n: u32, first: Line, second: Line| {
        if first == Line::Double || second == Line::Double {
            double_band(n, light)
        } else {
            (band(n, light), band(n, light))
        }
    };
    // Rows of the top and bottom horizontal strokes, columns of the left and right vertical.
    let (top_rows, bottom_rows) = strokes(h, arms[0], arms[1]);
    let (left_cols, right_cols) = strokes(w, arms[2], arms[3]);
    let mut out = Vec::new();
    if left {
        let (top, bottom) = trims(arms[0], right, up, down);
        let end = |near: bool| if near { left_cols.1 } else { right_cols.1 };
        out.push(rect((0, end(top)), top_rows));
        out.push(rect((0, end(bottom)), bottom_rows));
    }
    if right {
        let (top, bottom) = trims(arms[1], left, up, down);
        let start = |near: bool| if near { right_cols.0 } else { left_cols.0 };
        out.push(rect((start(top), w), top_rows));
        out.push(rect((start(bottom), w), bottom_rows));
    }
    if up {
        let (lhs, rhs) = trims(arms[2], down, left, right);
        let end = |near: bool| if near { top_rows.1 } else { bottom_rows.1 };
        out.push(rect(left_cols, (0, end(lhs))));
        out.push(rect(right_cols, (0, end(rhs))));
    }
    if down {
        let (lhs, rhs) = trims(arms[3], up, left, right);
        let start = |near: bool| if near { bottom_rows.0 } else { top_rows.0 };
        out.push(rect(left_cols, (start(lhs), h)));
        out.push(rect(right_cols, (start(rhs), h)));
    }
    out
}

/// `count` dashes along `0..n`, as `start..end` runs.
///
/// The gaps are all `gap` whole pixels, including the one across the cell boundary: the cell
/// starts with `gap / 2` and ends with the rest, so tiled cells keep the rhythm. The dashes
/// share what is left; when it does not divide evenly, the pixels left over are spread among
/// them (dash `i` ends at `round((i + 1) * total / count)`), so lengths differ by at most one
/// and the longer dashes are not bunched at one end. With a 1-pixel gap the first dash starts
/// at the edge (equal gaps leave no room for half a pixel there); a cell too short for `count`
/// dashes gets a solid line.
fn dash_runs(n: u32, count: u32) -> Vec<(u32, u32)> {
    let gap = (n / (2 * count)).max(1);
    if n < count * (gap + 1) {
        return vec![(0, n)];
    }
    let total = n - count * gap;
    // Where the dashes end, in dash pixels from the first one (rounded to the nearest pixel).
    let end = |i: u32| {
        let at = (u64::from(i) * u64::from(total) + u64::from(count / 2)) / u64::from(count);
        u32::try_from(at).unwrap_or(total)
    };
    let first = gap / 2;
    (0..count)
        .map(|i| {
            let (a, b) = (end(i), end(i + 1));
            (first + a + i * gap, first + b + i * gap)
        })
        .collect()
}

/// Dashed lines (U+2504..U+250B and U+254C..U+254F), on the same band as the solid line.
fn dash_rects(code: u32, arms: [Line; 4], w: u32, h: u32) -> Vec<Rect> {
    let count = match code {
        0x2504..=0x2507 => 3,
        0x2508..=0x250B => 4,
        _ => 2,
    };
    let (light, heavy) = thickness(w);
    let horizontal = arms[0] != Line::None;
    let weight = if horizontal { arms[0] } else { arms[2] };
    let thk = if weight == Line::Heavy { heavy } else { light };
    if horizontal {
        let rows = band(h, thk);
        dash_runs(w, count)
            .into_iter()
            .map(|x| rect(x, rows))
            .collect()
    } else {
        let cols = band(w, thk);
        dash_runs(h, count)
            .into_iter()
            .map(|y| rect(cols, y))
            .collect()
    }
}

/// Fills `out` with antialiased coverage: 4x4 samples per pixel tested with `inside`.
fn supersample(out: &mut [u8], w: u32, h: u32, inside: impl Fn(f64, f64) -> bool) {
    const N: u32 = 4;
    for y in 0..h {
        for x in 0..w {
            let mut hits = 0;
            for j in 0..N {
                for i in 0..N {
                    let sx = f64::from(x) + (f64::from(i) + 0.5) / f64::from(N);
                    let sy = f64::from(y) + (f64::from(j) + 0.5) / f64::from(N);
                    hits += u32::from(inside(sx, sy));
                }
            }
            let v = (hits * 255 + N * N / 2) / (N * N);
            out[y as usize * w as usize + x as usize] = u8::try_from(v).unwrap_or(u8::MAX);
        }
    }
}

/// Rounded corners (U+256D..U+2570): a quarter circle `t` pixels thick between the centre
/// lines of the light horizontal and vertical lines.
///
/// The radius is the shorter distance from the centre to the two edges the arc reaches, less
/// one pixel. The arc therefore ends inside the cell and the last pixel row/column before
/// each edge is the straight light line itself, at the exact rows/columns of `─` and `│`.
fn arc(code: u32, out: &mut [u8], w: u32, h: u32) {
    let (right, down) = match code {
        0x256D => (true, true),
        0x256E => (false, true),
        0x256F => (false, false),
        _ => (true, false),
    };
    let (light, _) = thickness(w);
    let (v0, v1) = band(w, light);
    let (h0, h1) = band(h, light);
    // Centre lines, and half thickness of each line and of the arc.
    let cx = f64::from(v0 + v1) / 2.0;
    let cy = f64::from(h0 + h1) / 2.0;
    let half_v = f64::from(v1 - v0) / 2.0;
    let half_h = f64::from(h1 - h0) / 2.0;
    let half = half_v.min(half_h);
    let reach_x = if right { f64::from(w) - cx } else { cx };
    let reach_y = if down { f64::from(h) - cy } else { cy };
    let radius = (reach_x.min(reach_y) - 1.0).max(0.0);
    supersample(out, w, h, |x, y| {
        // Distances from the centre along the horizontal arm and along the vertical one.
        let along_h = if right { x - cx } else { cx - x };
        let along_v = if down { y - cy } else { cy - y };
        if along_h >= radius && along_v.abs() <= half_h {
            return true;
        }
        if along_v >= radius && along_h.abs() <= half_v {
            return true;
        }
        along_h <= radius
            && along_v <= radius
            && ((along_h - radius).hypot(along_v - radius) - radius).abs() <= half
    });
}

/// Diagonals (U+2571..U+2573): corner to corner, `t` pixels thick across the line.
fn diagonal(code: u32, out: &mut [u8], w: u32, h: u32) {
    let (t, _) = thickness(w);
    let (wf, hf) = (f64::from(w), f64::from(h));
    let len = wf.hypot(hf);
    let half = f64::from(t) / 2.0;
    // ╱ joins (w, 0) and (0, h); ╲ joins (0, 0) and (w, h).
    let rising = |x: f64, y: f64| (hf * x + wf * y - wf * hf).abs() / len <= half;
    let falling = |x: f64, y: f64| (hf * x - wf * y).abs() / len <= half;
    supersample(out, w, h, |x, y| match code {
        0x2571 => rising(x, y),
        0x2572 => falling(x, y),
        _ => rising(x, y) || falling(x, y),
    });
}

/// Draws the box-drawing character `code` (U+2500..U+257F) into the zeroed `out`.
fn draw_box(code: u32, out: &mut [u8], w: u32, h: u32) {
    let arms = arms(code);
    let rects = match code {
        0x2504..=0x250B | 0x254C..=0x254F => dash_rects(code, arms, w, h),
        0x256D..=0x2570 => return arc(code, out, w, h),
        0x2571..=0x2573 => return diagonal(code, out, w, h),
        _ if arms.contains(&Line::Double) => double_rects(arms, w, h),
        _ => arm_rects(arms, w, h),
    };
    for r in rects {
        fill(out, w, h, r);
    }
}

/// Sets the pixels of `r`, clipped to the `w` by `h` cell, to full coverage.
fn fill(out: &mut [u8], w: u32, h: u32, r: Rect) {
    let (x1, y1) = (r.x1.min(w), r.y1.min(h));
    if r.x0 >= x1 {
        return;
    }
    for y in r.y0..y1 {
        let row = y as usize * w as usize;
        out[row + r.x0 as usize..row + x1 as usize].fill(255);
    }
}

/// Coverage of `ch` for a `width` by `height` cell, row by row (`width * height` bytes).
///
/// `None` when `ch` is not a box glyph, or the cell is empty or too large to address.
pub(crate) fn coverage(ch: char, width: u32, height: u32) -> Option<Vec<u8>> {
    if !is_box_glyph(ch) || width == 0 || height == 0 {
        return None;
    }
    let len = usize::try_from(width.checked_mul(height)?).ok()?;
    let code = ch as u32;
    let mut out = vec![0; len];
    if code < 0x2580 {
        draw_box(code, &mut out, width, height);
    } else {
        let (rects, shade) = block_shape(code, width, height);
        out.fill(shade);
        for r in rects {
            fill(&mut out, width, height, r);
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

    fn box_chars() -> impl Iterator<Item = char> {
        (0x2500u32..=0x257F).map(|c| char::from_u32(c).unwrap())
    }

    /// Antialiased shapes: the rounded corners and the diagonals.
    fn is_curved(ch: char) -> bool {
        (0x256D..=0x2573).contains(&(ch as u32))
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

    #[test]
    fn every_box_char_has_a_shape() {
        let (w, h) = (9, 19);
        for ch in box_chars() {
            let c = coverage(ch, w, h).unwrap_or_else(|| panic!("{ch} has no shape"));
            assert!(c.iter().any(|&v| v > 0), "{ch} is empty");
            if !is_curved(ch) {
                assert!(c.iter().all(|&v| v == 0 || v == 255), "{ch} is not binary");
            }
        }
    }

    #[test]
    fn box_chars_survive_tiny_cells() {
        for ch in box_chars() {
            for (w, h) in [(1, 1), (2, 3), (4, 8), (1, 19), (9, 1)] {
                let c = coverage(ch, w, h).unwrap_or_else(|| panic!("{ch} {w}x{h}"));
                assert_eq!(c.len(), (w * h) as usize);
            }
            assert!(coverage(ch, 70_000, 70_000).is_none());
        }
    }
}
