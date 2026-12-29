//! The marks over a row's logo: the spinner while an agent works, the dot when it is done.

use dolf_render::{Canvas, Color, RectF};

use super::RowStatus;
use crate::chrome::theme::{DISABLED, DONE_GREEN, TEXT, TEXT_SECONDARY};

/// Side of the status square on a row logo.
pub const STATUS: f32 = 8.0;

/// How far the status square sticks out of the logo's top-right corner, right and up.
pub const STATUS_OFFSET: f32 = 3.0;

/// Number of dots of the Working spinner.
pub const SPINNER_DOTS: u8 = 8;

/// Diameter of a spinner dot.
const SPINNER_DOT: f32 = 2.0;

/// Radius of the circle the spinner dots sit on (to their centres).
const SPINNER_RADIUS: f32 = 3.0;

/// Diameter of the disc in the row's fill under the spinner, which hides the logo behind it.
const SPINNER_DISC: f32 = 10.0;

/// Diameter of the Done dot.
const DONE_DOT: f32 = 7.0;

/// Width of the ring in the row's fill around the Done dot.
const DONE_RING: f32 = 1.0;

/// Use the same mark on a session and on its focused tab.
pub(in crate::chrome) fn draw_badge(
    c: &mut dyn Canvas,
    logo: RectF,
    status: RowStatus,
    fill: Color,
) {
    let area = RectF {
        x: logo.x + logo.w - STATUS + STATUS_OFFSET,
        y: logo.y - STATUS_OFFSET,
        w: STATUS,
        h: STATUS,
    };
    draw_mark(c, area, status, fill);
}

/// The mark of `status` in the square `area`, over `fill`.
pub(in crate::chrome) fn draw_mark(
    c: &mut dyn Canvas,
    area: RectF,
    status: RowStatus,
    fill: Color,
) {
    match status {
        RowStatus::None | RowStatus::Waiting => {}
        RowStatus::Working { phase } => draw_spinner(c, area, phase, fill),
        RowStatus::Done => draw_done_dot(c, area, fill),
    }
}

/// The Working spinner in the status square `sq`, over a disc in the row's fill `fill` that
/// hides the logo behind it: [`SPINNER_DOTS`] dots on a circle, clockwise from the top. The dot
/// `phase` is lit, the one before it fades, the rest are dim (the canvas has no alpha, so the
/// trail is three solid colours).
fn draw_spinner(c: &mut dyn Canvas, sq: RectF, phase: u8, fill: Color) {
    let lit = phase % SPINNER_DOTS;
    let trail = (lit + SPINNER_DOTS - 1) % SPINNER_DOTS;
    let (cx, cy) = (sq.x + sq.w / 2.0, sq.y + sq.h / 2.0);
    c.fill_round_rect(
        RectF {
            x: cx - SPINNER_DISC / 2.0,
            y: cy - SPINNER_DISC / 2.0,
            w: SPINNER_DISC,
            h: SPINNER_DISC,
        },
        SPINNER_DISC / 2.0,
        fill,
    );
    for k in 0..SPINNER_DOTS {
        let angle = f32::from(k) * std::f32::consts::TAU / f32::from(SPINNER_DOTS);
        let (x, y) = (
            cx + SPINNER_RADIUS * angle.sin(),
            cy - SPINNER_RADIUS * angle.cos(),
        );
        let color = if k == lit {
            TEXT
        } else if k == trail {
            TEXT_SECONDARY
        } else {
            DISABLED
        };
        c.fill_round_rect(
            RectF {
                x: x - SPINNER_DOT / 2.0,
                y: y - SPINNER_DOT / 2.0,
                w: SPINNER_DOT,
                h: SPINNER_DOT,
            },
            SPINNER_DOT / 2.0,
            color,
        );
    }
}

/// The Done dot, centred in the status square `sq`, over a ring in the row's fill `fill` that
/// sets it apart from the logo.
fn draw_done_dot(c: &mut dyn Canvas, sq: RectF, fill: Color) {
    let (cx, cy) = (sq.x + sq.w / 2.0, sq.y + sq.h / 2.0);
    let disc = |d: f32| RectF {
        x: cx - d / 2.0,
        y: cy - d / 2.0,
        w: d,
        h: d,
    };
    let ring = DONE_DOT + 2.0 * DONE_RING;
    c.fill_round_rect(disc(ring), ring / 2.0, fill);
    c.fill_round_rect(disc(DONE_DOT), DONE_DOT / 2.0, DONE_GREEN);
}
