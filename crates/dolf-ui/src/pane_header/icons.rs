//! The icons of the buttons: outlines in a box of 16 DIP. The font has none for a split.

use dolf_render::{Canvas, Color, RectF};

use super::HeaderButton;

const BOX: f32 = 16.0;
const STROKE: f32 = 1.2;

/// A line from a point of the box to another: x, y, x, y.
type Stroke = [f32; 4];

const RIGHT: [Stroke; 1] = [[8.0, 2.5, 8.0, 13.5]];
const DOWN: [Stroke; 1] = [[2.0, 8.0, 14.0, 8.0]];
const MAXIMIZE: [Stroke; 6] = [
    [9.5, 3.0, 13.0, 3.0],
    [13.0, 3.0, 13.0, 6.5],
    [13.0, 3.0, 9.0, 7.0],
    [6.5, 13.0, 3.0, 13.0],
    [3.0, 13.0, 3.0, 9.5],
    [3.0, 13.0, 7.0, 9.0],
];
const RESTORE: [Stroke; 6] = [
    [12.5, 7.0, 9.0, 7.0],
    [9.0, 7.0, 9.0, 3.5],
    [9.0, 7.0, 13.0, 3.0],
    [3.5, 9.0, 7.0, 9.0],
    [7.0, 9.0, 7.0, 12.5],
    [7.0, 9.0, 3.0, 13.0],
];
const CLOSE: [Stroke; 2] = [[4.0, 4.0, 12.0, 12.0], [12.0, 4.0, 4.0, 12.0]];

/// Draws the icon of `button` in the middle of `place`; the one of a maximized pane restores it.
pub(super) fn draw(
    c: &mut dyn Canvas,
    button: HeaderButton,
    maximized: bool,
    place: RectF,
    color: Color,
) {
    let (x, y) = (
        place.x + (place.w - BOX) / 2.0,
        place.y + (place.h - BOX) / 2.0,
    );
    let (frame, strokes): (bool, &[Stroke]) = match button {
        HeaderButton::SplitRight => (true, &RIGHT),
        HeaderButton::SplitDown => (true, &DOWN),
        HeaderButton::Maximize if maximized => (false, &RESTORE),
        HeaderButton::Maximize => (false, &MAXIMIZE),
        HeaderButton::Close => (false, &CLOSE),
    };
    if frame {
        let pane = RectF {
            x: x + 2.0,
            y: y + 2.5,
            w: 12.0,
            h: 11.0,
        };
        c.stroke_round_rect(pane, 2.0, STROKE, color);
    }
    for [x0, y0, x1, y1] in strokes {
        c.line((x + x0, y + y0), (x + x1, y + y1), STROKE, color);
    }
}

/// The six dots that say that a pane can be dragged, in the place of its logo.
pub(super) fn grip(c: &mut dyn Canvas, place: RectF, color: Color) {
    const DOT: f32 = 2.4;
    let (x, y) = (place.x + place.w / 2.0, place.y + place.h / 2.0);
    for dx in [-2.5, 2.5] {
        for dy in [-4.5, 0.0, 4.5] {
            let dot = RectF {
                x: x + dx - DOT / 2.0,
                y: y + dy - DOT / 2.0,
                w: DOT,
                h: DOT,
            };
            c.fill_round_rect(dot, DOT / 2.0, color);
        }
    }
}
