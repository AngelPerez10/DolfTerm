//! Rounded corners and diagonals, antialiased.

use super::lines::{band, thickness};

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
pub(super) fn arc(code: u32, out: &mut [u8], w: u32, h: u32) {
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
pub(super) fn diagonal(code: u32, out: &mut [u8], w: u32, h: u32) {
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
