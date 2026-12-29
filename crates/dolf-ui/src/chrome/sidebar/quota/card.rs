//! Read-only usage popover anchored above a footer logo.

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use super::{Meter, Meters, fraction, label, percentage, spent_color};
use crate::chrome::theme::{
    BAR_BORDER, BG, INPUT_BAR, LABEL, MINI_BAR, OUTPUT_BAR, TEXT, TEXT_SECONDARY, TOOLTIP_BG,
    TOOLTIP_STROKE,
};
use crate::views::usage::{UsageLimit, UsageSource, WEEKDAYS, format_tokens};

const EDGE: f32 = 8.0;
const PAD: f32 = 16.0;
const WIDTH: f32 = 312.0;
const ROW: f32 = 42.0;
const CHART: f32 = 144.0;

fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}

fn rule(c: &mut dyn Canvas, r: RectF) {
    c.fill_rect(rect(r.x, r.y, r.w, 1.0), BAR_BORDER);
}

fn header(c: &mut dyn Canvas, r: RectF, logo: LogoId, name: &str, source: &UsageSource) {
    c.logo(logo, rect(r.x, r.y + 1.0, 18.0, 18.0));
    let stamp = match source {
        UsageSource::Read(t) => t.as_str(),
        UsageSource::Off => "Off",
        UsageSource::Reading => "Reading…",
        UsageSource::Failed => "Unavailable",
    };
    let w = c.measure(stamp, TextStyle::Small).min(92.0);
    c.text(
        rect(r.x + 26.0, r.y, r.w - 34.0 - w, 20.0),
        name,
        TextStyle::Title,
        TEXT,
        Align::Start,
    );
    c.text(
        rect(r.x + r.w - w, r.y, w, 20.0),
        stamp,
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::End,
    );
}

fn window(c: &mut dyn Canvas, r: RectF, limit: &UsageLimit, selected: bool) {
    let window = if limit.window == "weekly" {
        "Weekly"
    } else {
        "5 hours"
    };
    let percent = format!("{} used", percentage(limit.used_permille));
    let pct_w = c.measure(&percent, TextStyle::BodySemi);
    let color = if selected { spent_color(limit) } else { LABEL };
    c.text(
        rect(r.x, r.y, 58.0, 18.0),
        window,
        TextStyle::BodySemi,
        TEXT,
        Align::Start,
    );
    let reset = format!("Resets {}", limit.resets);
    c.text(
        rect(r.x + 60.0, r.y, r.w - pct_w - 68.0, 18.0),
        &reset,
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::Start,
    );
    c.text(
        rect(r.x + r.w - pct_w, r.y, pct_w, 18.0),
        &percent,
        TextStyle::BodySemi,
        color,
        Align::End,
    );
    let track = rect(r.x, r.y + 24.0, r.w, 4.0);
    c.fill_round_rect(track, 2.0, BAR_BORDER);
    if limit.used_permille > 0 {
        let w = (r.w * fraction(limit.used_permille)).max(1.0);
        c.fill_round_rect(
            RectF { w, ..track },
            (w / 2.0).min(2.0),
            if selected || limit.is_high() {
                spent_color(limit)
            } else {
                MINI_BAR
            },
        );
    }
}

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

fn chart(c: &mut dyn Canvas, r: RectF, meter: &Meter) {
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

fn message(c: &mut dyn Canvas, r: RectF, text: &str) {
    c.text(
        rect(r.x, r.y, r.w, 20.0),
        text,
        TextStyle::Body,
        TEXT_SECONDARY,
        Align::Start,
    );
}

fn unavailable(source: &UsageSource, meter: Option<&Meter>) -> &'static str {
    match source {
        UsageSource::Reading => "Reading local usage…",
        UsageSource::Off => "Agent usage is turned off",
        UsageSource::Failed => "Could not read local usage",
        UsageSource::Read(_) if meter.is_none() => "Usage unavailable for this agent",
        UsageSource::Read(_) => "No current plan limits reported",
    }
}

pub(super) fn draw(
    c: &mut dyn Canvas,
    client: RectF,
    anchor: (f32, f32),
    meters: &Meters,
    logo: LogoId,
    now: i64,
) {
    let meter = meters.get(logo);
    let primary = meters.primary(logo, now);
    let count = meter.map_or(0, |m| m.windows(now).count());
    let waiting = count == 0
        && matches!(logo, LogoId::Claude | LogoId::OpenAi)
        && !matches!(meters.source, UsageSource::Off);
    let limits_h = match count {
        0 if waiting => 62.0,
        0 => 34.0,
        1 => ROW,
        _ => ROW * 2.0,
    };
    let history = meter.filter(|m| m.total.total() > 0);
    let bottom = anchor.1 - 24.0;
    let available = bottom - client.y - EDGE;
    let w = WIDTH.min(client.w - 2.0 * EDGE);
    let base = 50.0 + limits_h;
    if w < 264.0 || base > available {
        return;
    }
    let full = history.is_some() && base + CHART <= available;
    let summary = (count > 0 || history.is_some()) && base + 34.0 <= available;
    let h = base
        + if full {
            CHART
        } else if summary {
            34.0
        } else {
            0.0
        };
    let x = (anchor.0 - w / 2.0)
        .max(client.x + EDGE)
        .min(client.x + client.w - EDGE - w);
    let panel = rect(x, bottom - h, w, h);
    c.fill_round_rect(
        RectF {
            y: panel.y + 2.0,
            ..panel
        },
        10.0,
        BG,
    );
    c.fill_round_rect(panel, 10.0, TOOLTIP_BG);
    c.stroke_round_rect(panel, 10.0, 1.0, TOOLTIP_STROKE);
    let mut row = rect(x + PAD, panel.y + 14.0, w - 2.0 * PAD, 20.0);
    header(c, row, logo, label(logo, meter), &meters.source);
    row.y = panel.y + 48.0;
    if let Some(m) = meter
        && primary.is_some()
    {
        for limit in m.windows(now) {
            window(c, row, limit, primary == Some(limit));
            row.y += ROW;
        }
    } else {
        if waiting {
            let w = row.w / 2.0;
            for (x, period) in [(row.x, "5 hours"), (row.x + w, "Weekly")] {
                c.text(
                    rect(x, row.y, w - 32.0, 18.0),
                    period,
                    TextStyle::BodySemi,
                    TEXT,
                    Align::Start,
                );
                c.text(
                    rect(x + w - 29.0, row.y, 18.0, 18.0),
                    "—",
                    TextStyle::Body,
                    LABEL,
                    Align::End,
                );
            }
            row.y += 26.0;
        }
        message(c, row, unavailable(&meters.source, meter));
    }
    row.y = panel.y + base;
    if let Some(m) = history
        && full
    {
        chart(c, row, m);
    } else if summary {
        if let Some(m) = history {
            message(
                c,
                row,
                &format!("Last 7 days · {} tokens", format_tokens(m.total.total())),
            );
        } else {
            message(c, row, "No tokens in the last 7 days");
        }
    }
}
