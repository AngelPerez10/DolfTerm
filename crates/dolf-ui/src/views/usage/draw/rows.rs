//! What the lists share: columns, names and bars.

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use super::clip::Clip;
use super::rect;
use crate::chrome::theme::{LABEL, SURFACE_3, TEXT_SECONDARY};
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
    columns(row, 200.0, 44.0)
}

/// The columns of an AGENTS row.
pub(super) fn agent_columns(row: RectF) -> Cols {
    columns(row, 170.0, 52.0)
}

/// The columns of `row`; `name_max` is the widest the name area gets and `last` the width of
/// the last value column. The bar goes when there is no room for it.
fn columns(row: RectF, name_max: f32, last: f32) -> Cols {
    let right = row.x + row.w - 8.0;
    let name_x = row.x + 8.0;
    let mut widths = [64.0, 64.0, 64.0, last];
    if right - name_x - widths.iter().map(|w| w + 8.0).sum::<f32>() < NAME_MIN_W {
        widths[1] = 0.0;
    }
    let mut values = [rect(0.0, row.y, 0.0, row.h); 4];
    let mut x = right;
    for (value, w) in values.iter_mut().zip(widths).rev() {
        if w > 0.0 {
            x -= w;
            *value = rect(x, row.y, w, row.h);
            x -= 8.0;
        }
    }
    let room = (x - name_x).max(0.0);
    let (name_w, bar_w) = if room >= name_max + 8.0 + 40.0 {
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
        c.text(*r, s, TextStyle::Small, LABEL, Align::End);
    }
}

/// The values of a row, each in its column.
pub(super) fn draw_values(c: &mut Clip<'_>, cols: &Cols, values: [(String, Color); 4]) {
    for (r, (value, color)) in cols.values.iter().zip(values) {
        c.text(*r, &value, TextStyle::Body, color, Align::End);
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

/// A bar of `fraction` of `area`, 6 DIP tall and centred.
pub(super) fn draw_bar(c: &mut Clip<'_>, area: RectF, fraction: f32, color: Color) {
    if area.w > 0.0 {
        let track = rect(area.x, area.y + area.h / 2.0 - 3.0, area.w, 6.0);
        c.fill_round_rect(track, 3.0, SURFACE_3);
    }
    let w = area.w * fraction;
    if w >= 1.0 {
        c.fill_round_rect(
            rect(area.x, area.y + area.h / 2.0 - 3.0, w, 6.0),
            3.0,
            color,
        );
    }
}
