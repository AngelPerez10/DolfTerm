//! Straight lines: light, heavy, double and dashed.

use super::{FIRST, Rect, rect};

/// Weight of one arm of a box-drawing character.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Line {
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
pub(super) fn arms(code: u32) -> [Line; 4] {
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
pub(super) fn thickness(w: u32) -> (u32, u32) {
    let light = (w.saturating_add(4) / 8).max(1);
    (light, (light + 1).max(2 * light))
}

/// A band of `thk` pixels (at most `n`) centred in `0..n`, rounding towards 0.
pub(super) fn band(n: u32, thk: u32) -> (u32, u32) {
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

/// Light and heavy lines: one rectangle per arm. An arm runs from its cell edge across the
/// perpendicular centre band, so that crosses and tees have no gap.
pub(super) fn arm_rects(arms: [Line; 4], w: u32, h: u32) -> Vec<Rect> {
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
pub(super) fn double_rects(arms: [Line; 4], w: u32, h: u32) -> Vec<Rect> {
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
pub(super) fn dash_runs(n: u32, count: u32) -> Vec<(u32, u32)> {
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
pub(super) fn dash_rects(code: u32, arms: [Line; 4], w: u32, h: u32) -> Vec<Rect> {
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
