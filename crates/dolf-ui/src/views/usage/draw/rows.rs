//! What the lists share: columns, names and bars.

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use super::clip::Clip;
use super::rect;
use crate::chrome::theme::{CARD_STROKE, TEXT_SECONDARY, USAGE_MUTED, USAGE_TRACK};
use crate::views::usage::layout::visible;
use crate::views::usage::texts::DASH;

pub(super) const ROW_RADIUS: f32 = 6.0;

/// Columns of a MODELS or AGENTS row: name area (logo and name), bar, then the values: input,
/// output, cost, and tasks or time.
pub(super) struct Cols {
    pub(super) name: RectF,
    pub(super) bar: RectF,
    pub(super) values: [RectF; 4],
}

/// A row whose name would get less than this gives up its output column.
const NAME_MIN_W: f32 = 120.0;

/// The columns of a MODELS row.
pub(super) fn model_columns(row: RectF) -> Cols {
    columns(row, 168.0, 44.0)
}

/// The columns of an AGENTS row.
pub(super) fn agent_columns(row: RectF) -> Cols {
    columns(row, 126.0, 46.0)
}

/// The columns of `row`; `name_max` is the widest the name area gets and `last` the width of
/// the last value column. The bar goes when there is no room for it.
fn columns(row: RectF, name_max: f32, last: f32) -> Cols {
    let normal = if row.w < 540.0 {
        [54.0, 54.0, 72.0, last]
    } else {
        [64.0, 64.0, 80.0, last]
    };
    let min_w = NAME_MIN_W + 16.0 + normal.iter().map(|w| w + 8.0).sum::<f32>();
    let (widths, pad, gap) = if row.w < min_w {
        ([50.0, 0.0, 64.0, 37.0], 4.0, 5.0)
    } else {
        (normal, 8.0, 8.0)
    };
    let right = row.x + row.w - pad;
    let name_x = row.x + pad;
    let mut values = [rect(0.0, row.y, 0.0, row.h); 4];
    let mut x = right;
    for (value, w) in values.iter_mut().zip(widths).rev() {
        if w > 0.0 {
            x -= w;
            *value = rect(x, row.y, w, row.h);
            x -= gap;
        }
    }
    let room = (x - name_x).max(0.0);
    let (name_w, bar_w) = if room >= name_max + 8.0 + 28.0 {
        (name_max, room - name_max - 8.0)
    } else {
        (room, 0.0)
    };
    // Values that do not fit in the row are dropped.
    for v in &mut values {
        if v.x < name_x {
            v.w = 0.0;
        }
    }
    Cols {
        name: rect(name_x, row.y, name_w, row.h),
        bar: rect(name_x + name_w + 8.0, row.y, bar_w, row.h),
        values,
    }
}

pub(super) fn draw_columns_head(c: &mut Clip<'_>, row: RectF, cols: &Cols, last: &str) {
    if !visible(c.pane, row) {
        return;
    }
    for (r, s) in cols
        .values
        .iter()
        .zip(["input", "output", "est. cost", last])
    {
        c.text(*r, s, TextStyle::Small, USAGE_MUTED, Align::End);
    }
}

/// The values of a row, each in its column.
pub(super) fn draw_values(c: &mut Clip<'_>, cols: &Cols, values: [(String, Color); 4]) {
    for (r, (value, color)) in cols.values.iter().zip(values) {
        if r.w > 0.0 {
            let style = if c.measure(&value, TextStyle::Body) > r.w {
                TextStyle::Tiny
            } else {
                TextStyle::Body
            };
            c.text(*r, &value, style, color, Align::End);
        }
    }
}

/// A list row with nothing in it: "—" for the name and each value.
pub(super) fn draw_skeleton_row(c: &mut Clip<'_>, row: RectF, cols: &Cols) {
    if !visible(c.pane, row) {
        return;
    }
    c.text(
        cols.name,
        DASH,
        TextStyle::Body,
        TEXT_SECONDARY,
        Align::Start,
    );
    for r in &cols.values {
        c.text(*r, DASH, TextStyle::Body, TEXT_SECONDARY, Align::End);
    }
}

/// The name area of a row: a logo (or a dot) of `logo_size`, then the name.
pub(super) fn draw_name(
    c: &mut Clip<'_>,
    name: RectF,
    logo: Option<LogoId>,
    dot: Color,
    logo_size: f32,
    label: &str,
    color: Color,
) {
    let ly = name.y + (name.h - logo_size) / 2.0;
    if name.w >= logo_size {
        match logo {
            Some(id) => c.logo(id, rect(name.x, ly, logo_size, logo_size)),
            None => c.fill_round_rect(
                rect(
                    name.x + logo_size / 2.0 - 4.0,
                    name.y + name.h / 2.0 - 4.0,
                    8.0,
                    8.0,
                ),
                4.0,
                dot,
            ),
        }
    }
    let tx = name.x + logo_size + 10.0;
    c.text(
        rect(tx, name.y, (name.x + name.w - tx).max(0.0), name.h),
        label,
        TextStyle::Body,
        color,
        Align::Start,
    );
}

/// A faint rule above each numeric row, including the first one below the headings.
pub(super) fn row_rule(c: &mut Clip<'_>, row: RectF) {
    c.plot(rect(row.x, row.y, row.w, 1.0), 0.0, CARD_STROKE);
}

/// The bar and its track share the same geometry and clip independently when scrolling.
pub(super) fn draw_bar(c: &mut Clip<'_>, area: RectF, fraction: f32, color: Color) {
    let track = rect(area.x, area.y + area.h / 2.0 - 3.0, area.w, 6.0);
    c.plot(track, 3.0, USAGE_TRACK);
    let w = area.w * fraction;
    if w >= 1.0 {
        c.plot(RectF { w, ..track }, 3.0_f32.min(w / 2.0), color);
    }
}
