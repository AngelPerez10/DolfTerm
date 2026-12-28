//! The tooltip of a button: its name and, dimmer, its shortcut or why it does nothing yet.

use dolf_render::{Align, Canvas, RectF, TextStyle};

use super::theme::{ICON_RADIUS, TEXT, TEXT_SECONDARY, TOOLTIP_BG, TOOLTIP_STROKE};

const H: f32 = 28.0;
const PAD: f32 = 10.0;
/// Space between the name and the shortcut.
const GAP: f32 = 10.0;
/// Space between the button and the tooltip.
const OFFSET: f32 = 6.0;
/// Space kept to the edges of the window.
const EDGE: f32 = 4.0;

/// Where a tooltip `w` wide goes: centred under the button `anchor`, or over it at the bottom of
/// `client`, and always inside it.
fn place(client: RectF, anchor: RectF, w: f32) -> RectF {
    let right = client.x + client.w - EDGE - w;
    let below = anchor.y + anchor.h + OFFSET;
    let y = if below + H + EDGE <= client.y + client.h {
        below
    } else {
        (anchor.y - OFFSET - H).max(client.y)
    };
    RectF {
        x: (anchor.x + (anchor.w - w) / 2.0)
            .min(right)
            .max(client.x + EDGE),
        y,
        w,
        h: H,
    }
}

/// Draws the tooltip of the button `anchor`, last, over everything.
pub fn draw_tooltip(
    c: &mut dyn Canvas,
    client: RectF,
    anchor: RectF,
    name: &str,
    detail: Option<&str>,
) {
    let name_w = c.measure(name, TextStyle::Small);
    let detail_w = detail.map_or(0.0, |d| GAP + c.measure(d, TextStyle::Small));
    let r = place(client, anchor, 2.0 * PAD + name_w + detail_w);
    c.fill_round_rect(r, ICON_RADIUS, TOOLTIP_BG);
    c.stroke_round_rect(r, ICON_RADIUS, 1.0, TOOLTIP_STROKE);
    let name_r = RectF {
        x: r.x + PAD,
        w: name_w,
        ..r
    };
    c.text(name_r, name, TextStyle::Small, TEXT, Align::Start);
    if let Some(detail) = detail {
        let detail_r = RectF {
            x: r.x + PAD + name_w,
            w: detail_w,
            ..r
        };
        c.text(
            detail_r,
            detail,
            TextStyle::Small,
            TEXT_SECONDARY,
            Align::End,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::recorder::RecordingCanvas;

    const CLIENT: RectF = RectF {
        x: 0.0,
        y: 0.0,
        w: 640.0,
        h: 400.0,
    };

    fn button(x: f32, y: f32) -> RectF {
        RectF {
            x,
            y,
            w: 32.0,
            h: 32.0,
        }
    }

    fn shown(anchor: RectF, detail: Option<&str>) -> (RectF, RecordingCanvas) {
        let mut c = RecordingCanvas::new(1.0);
        draw_tooltip(&mut c, CLIENT, anchor, "New session", detail);
        let r = c.fills().next().expect("background").0;
        (r, c)
    }

    #[test]
    fn it_shows_the_name_and_the_shortcut_under_the_button() {
        let anchor = button(300.0, 6.0);
        let (r, c) = shown(anchor, Some("Ctrl+Shift+T"));
        assert!(c.has_text("New session") && c.has_text("Ctrl+Shift+T"));
        assert!(r.y >= anchor.y + anchor.h);
        assert!((r.x + r.w / 2.0 - 316.0).abs() < 0.01, "centred");
        let (short, _) = shown(anchor, None);
        assert!(short.w < r.w);
    }

    #[test]
    fn it_stays_inside_the_window() {
        for (x, y) in [(0.0, 6.0), (608.0, 6.0), (300.0, 368.0), (608.0, 368.0)] {
            let (r, _) = shown(button(x, y), Some("Ctrl+Shift+T"));
            assert!(r.x >= 0.0 && r.x + r.w <= CLIENT.w, "{r:?}");
            assert!(r.y >= 0.0 && r.y + r.h <= CLIENT.h, "{r:?}");
            assert!(r.y >= y + 32.0 || r.y + r.h <= y, "off the button: {r:?}");
        }
    }
}
