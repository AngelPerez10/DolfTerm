//! The tokens of the last week, for an agent without a weekly plan.

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};

use super::Meter;
use super::card::{rect, rule};
use crate::chrome::theme::{INPUT_BAR, LABEL, OUTPUT_BAR, TEXT, TEXT_SECONDARY};
use crate::views::usage::{WEEKDAYS, format_tokens};

pub(super) const HEIGHT: f32 = 144.0;

fn legend(c: &mut dyn Canvas, r: RectF, color: Color, name: &str, n: u64) {
    c.fill_round_rect(rect(r.x, r.y + 5.0, 7.0, 7.0), 2.0, color);
    let value = format!("{name}  {}", format_tokens(n));
    c.text(
        rect(r.x + 13.0, r.y, r.w - 13.0, 17.0),
        &value,
        TextStyle::Small,
        LABEL,
        Align::Start,
    );
}

/// Ratios in thousandths avoid a lossy integer-to-float cast on large counters.
fn height(n: u64, max: u64) -> f32 {
    if n == 0 || max == 0 {
        return 0.0;
    }
    let units = u128::from(n) * 1000 / u128::from(max);
    (f32::from(u16::try_from(units).unwrap_or(1000)) * 0.048).max(1.0)
}

pub(super) fn draw(c: &mut dyn Canvas, r: RectF, meter: &Meter) {
    rule(c, r);
    c.text(
        rect(r.x, r.y + 10.0, r.w * 0.68, 18.0),
        "Tokens · Last 7 days",
        TextStyle::BodySemi,
        TEXT,
        Align::Start,
    );
    c.text(
        rect(r.x + r.w * 0.68, r.y + 10.0, r.w * 0.32, 18.0),
        &format_tokens(meter.total.total()),
        TextStyle::BodySemi,
        LABEL,
        Align::End,
    );
    let peak = meter
        .days
        .iter()
        .map(|t| t.input.max(t.output))
        .max()
        .unwrap_or_default();
    let step = r.w / 7.0;
    let bottom = r.y + 86.0;
    for y in [bottom - 48.0, bottom - 24.0, bottom] {
        rule(c, RectF { y, ..r });
    }
    let mut x = r.x;
    for (i, day) in meter.days.iter().enumerate() {
        let cx = x + step / 2.0;
        for (left, n, color) in [
            (cx - 8.0, day.input, INPUT_BAR),
            (cx + 1.0, day.output, OUTPUT_BAR),
        ] {
            let h = height(n, peak);
            if h > 0.0 {
                c.fill_round_rect(rect(left, bottom - h, 7.0, h), (h / 2.0).min(1.5), color);
            }
        }
        let name = WEEKDAYS[(meter.today + 1 + i) % 7];
        let color = if i == 6 { TEXT } else { TEXT_SECONDARY };
        c.text(
            rect(x, bottom + 4.0, step, 16.0),
            name,
            TextStyle::Small,
            color,
            Align::Center,
        );
        x += step;
    }
    legend(
        c,
        rect(r.x, r.y + 115.0, r.w / 2.0, 17.0),
        INPUT_BAR,
        "Input",
        meter.total.input,
    );
    legend(
        c,
        rect(r.x + r.w / 2.0, r.y + 115.0, r.w / 2.0, 17.0),
        OUTPUT_BAR,
        "Output",
        meter.total.output,
    );
}
