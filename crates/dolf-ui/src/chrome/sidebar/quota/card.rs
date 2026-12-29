//! Read-only usage popover anchored above a footer logo: what is left of the weekly plan, how the
//! week goes, and what is left of the 5-hour window.

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use super::{Meter, Meters, fraction, label, left, pace, percentage, spent_color, tokens};
use crate::chrome::theme::{BAR_BORDER, BG, LABEL, METER_BG, METER_STROKE, TEXT, TEXT_SECONDARY};
use crate::views::usage::{UsageLimit, UsageSource, format_tokens};

const EDGE: f32 = 8.0;
const PAD: f32 = 16.0;
const RADIUS: f32 = 12.0;
const WIDTH: f32 = 312.0;
/// Heights of its parts, each with the space under it.
const HEAD: f32 = 46.0;
const MAIN: f32 = 80.0;
const OTHER: f32 = 48.0;
const WAITING: f32 = 58.0;
const LINE: f32 = 30.0;
const BOTTOM: f32 = 6.0;

pub(super) fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}

pub(super) fn rule(c: &mut dyn Canvas, r: RectF) {
    c.fill_rect(rect(r.x, r.y, r.w, 1.0), BAR_BORDER);
}

/// `start` and `end` at the two sides of a line; `end` is never cut.
fn sides(
    c: &mut dyn Canvas,
    r: RectF,
    (start, style, color): (&str, TextStyle, Color),
    (end, end_style, end_color): (&str, TextStyle, Color),
) {
    let w = c.measure(end, end_style).min(r.w);
    c.text(
        rect(r.x + r.w - w, r.y, w, r.h),
        end,
        end_style,
        end_color,
        Align::End,
    );
    let room = r.w - w - 8.0;
    if room > 0.0 {
        c.text(rect(r.x, r.y, room, r.h), start, style, color, Align::Start);
    }
}

fn header(c: &mut dyn Canvas, r: RectF, logo: LogoId, meters: &Meters, now: i64) {
    c.logo(logo, rect(r.x, r.y, 20.0, 20.0));
    let meter = meters.get(logo);
    let limits = meter.filter(|m| m.primary(now).is_some());
    let stamp = match &meters.source {
        UsageSource::Read(t) => limits.and_then(|m| m.seen.as_ref()).unwrap_or(t),
        UsageSource::Off => "Off",
        UsageSource::Reading => "Reading…",
        UsageSource::Failed => "Unavailable",
    };
    sides(
        c,
        rect(r.x + 30.0, r.y, r.w - 30.0, 20.0),
        (label(logo, meter), TextStyle::Title, TEXT),
        (stamp, TextStyle::Small, TEXT_SECONDARY),
    );
}

/// What is left of `limit`, as a bar.
fn bar(c: &mut dyn Canvas, r: RectF, limit: &UsageLimit) {
    c.fill_round_rect(r, r.h / 2.0, BAR_BORDER);
    let left = left(limit.used_permille);
    if left > 0 {
        let w = (r.w * fraction(left)).max(1.0);
        c.fill_round_rect(
            RectF { w, ..r },
            (w / 2.0).min(r.h / 2.0),
            spent_color(limit),
        );
    }
}

/// The plan's main window: what is left of it, large.
fn main(c: &mut dyn Canvas, r: RectF, limit: &UsageLimit) {
    let amount = percentage(left(limit.used_permille));
    let w = c.measure(&amount, TextStyle::Kpi);
    c.text(
        rect(r.x, r.y, w, 38.0),
        &amount,
        TextStyle::Kpi,
        TEXT,
        Align::Start,
    );
    let period = if limit.window == "weekly" {
        "available this week"
    } else {
        "available for 5 hours"
    };
    c.text(
        rect(r.x + w + 10.0, r.y + 11.0, r.w - w - 10.0, 20.0),
        period,
        TextStyle::Body,
        TEXT_SECONDARY,
        Align::Start,
    );
    bar(c, rect(r.x, r.y + 44.0, r.w, 4.0), limit);
    let used = format!("{} used", percentage(limit.used_permille));
    sides(
        c,
        rect(r.x, r.y + 54.0, r.w, 18.0),
        (&used, TextStyle::Small, TEXT_SECONDARY),
        (&limit.when(), TextStyle::Small, TEXT_SECONDARY),
    );
}

/// The 5-hour window under a weekly one.
fn other(c: &mut dyn Canvas, r: RectF, limit: &UsageLimit) {
    rule(c, r);
    let amount = format!("{} available", percentage(left(limit.used_permille)));
    // Always in less than 5 hours: the day, past midnight, is not needed and does not fit.
    let reset = match limit.resets.rsplit(' ').next() {
        Some(time) if !time.is_empty() => format!("Resets {time}"),
        _ => limit.when(),
    };
    let name_w = c.measure("5 hours", TextStyle::BodySemi);
    let line = rect(r.x, r.y + 10.0, r.w, 18.0);
    c.text(
        RectF { w: name_w, ..line },
        "5 hours",
        TextStyle::BodySemi,
        TEXT,
        Align::Start,
    );
    sides(
        c,
        rect(r.x + name_w + 10.0, line.y, r.w - name_w - 10.0, 18.0),
        (&reset, TextStyle::Small, TEXT_SECONDARY),
        (&amount, TextStyle::Small, LABEL),
    );
    bar(c, rect(r.x, r.y + 34.0, r.w, 3.0), limit);
}

fn message(c: &mut dyn Canvas, r: RectF, text: &str) {
    let r = rect(r.x, r.y, r.w, 20.0);
    c.text(r, text, TextStyle::Body, TEXT_SECONDARY, Align::Start);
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

/// Two windows that are not known yet.
fn waiting(c: &mut dyn Canvas, r: RectF, text: &str) {
    let w = r.w / 2.0;
    for (x, period) in [(r.x, "5 hours"), (r.x + w, "Weekly")] {
        sides(
            c,
            rect(x, r.y, w - 11.0, 18.0),
            (period, TextStyle::BodySemi, TEXT),
            ("—", TextStyle::Body, LABEL),
        );
    }
    message(c, RectF { y: r.y + 26.0, ..r }, text);
}

/// A part of the card, from the top.
#[derive(Clone, Copy)]
enum Part<'a> {
    Main(&'a UsageLimit),
    Pace(&'a pace::Pace, &'a UsageLimit),
    Other(&'a UsageLimit),
    Waiting(&'static str),
    Message(&'static str),
    Tokens(&'a Meter),
    /// The tokens in a line, where their chart does not fit.
    Total(&'a Meter),
}

impl Part<'_> {
    fn height(self) -> f32 {
        match self {
            Part::Main(_) => MAIN,
            Part::Pace(..) => pace::HEIGHT,
            Part::Other(_) => OTHER,
            Part::Waiting(_) => WAITING,
            Part::Tokens(_) => tokens::HEIGHT,
            Part::Message(_) | Part::Total(_) => LINE,
        }
    }

    fn draw(self, c: &mut dyn Canvas, r: RectF, now: i64) {
        match self {
            Part::Main(limit) => main(c, r, limit),
            Part::Pace(pace, limit) => pace::draw(c, r, pace, spent_color(limit), now),
            Part::Other(limit) => other(c, r, limit),
            Part::Waiting(text) => waiting(c, r, text),
            Part::Message(text) => message(c, r, text),
            Part::Tokens(meter) => tokens::draw(c, r, meter),
            Part::Total(meter) => {
                let tokens = format_tokens(meter.total.total());
                message(c, r, &format!("Last 7 days · {tokens} tokens"));
            }
        }
    }
}

/// What the card says of `logo` in `room`; `None` if not even the least of it fits.
fn parts(meters: &Meters, logo: LogoId, now: i64, room: f32) -> Option<Vec<Part<'_>>> {
    let meter = meters.get(logo);
    let window = |slot: usize| {
        let window = meter?.windows[slot].as_ref();
        window.filter(|w| w.resets_at > now).map(|w| &w.limit)
    };
    let (hours, week) = (window(0), window(1));
    let known = matches!(logo, LogoId::Claude | LogoId::OpenAi)
        && !matches!(meters.source, UsageSource::Off);
    let mut parts = Vec::new();
    match week.or(hours) {
        Some(limit) => parts.push(Part::Main(limit)),
        None if known => parts.push(Part::Waiting(unavailable(&meters.source, meter))),
        None => parts.push(Part::Message(unavailable(&meters.source, meter))),
    }
    if week.is_some() {
        parts.extend(hours.map(Part::Other));
    }
    let mut free = room - parts.iter().map(|p| p.height()).sum::<f32>();
    if free < 0.0 {
        return None;
    }
    if let Some(week) = week
        && let Some(pace) = meter.and_then(|m| m.pace.as_ref())
        && pace::HEIGHT <= free
    {
        free -= pace::HEIGHT;
        parts.insert(1, Part::Pace(pace, week));
    }
    if let Some(meter) = meter.filter(|m| m.total.total() > 0) {
        if week.is_none() && tokens::HEIGHT <= free {
            parts.push(Part::Tokens(meter));
        } else if week.is_none() && LINE <= free {
            parts.push(Part::Total(meter));
        }
    }
    Some(parts)
}

pub(super) fn draw(
    c: &mut dyn Canvas,
    client: RectF,
    anchor: (f32, f32),
    meters: &Meters,
    logo: LogoId,
    now: i64,
) {
    let bottom = anchor.1 - 27.0;
    let w = WIDTH.min(client.w - 2.0 * EDGE);
    let room = bottom - client.y - EDGE - HEAD - BOTTOM;
    if w < 264.0 {
        return;
    }
    let Some(parts) = parts(meters, logo, now, room) else {
        return;
    };
    let h = HEAD + BOTTOM + parts.iter().map(|p| p.height()).sum::<f32>();
    let x = (anchor.0 - w / 2.0)
        .max(client.x + EDGE)
        .min(client.x + client.w - EDGE - w);
    let panel = rect(x, bottom - h, w, h);
    c.fill_round_rect(
        RectF {
            y: panel.y + 2.0,
            ..panel
        },
        RADIUS,
        BG,
    );
    c.fill_round_rect(panel, RADIUS, METER_BG);
    c.stroke_round_rect(panel, RADIUS, 1.0, METER_STROKE);
    let mut row = rect(x + PAD, panel.y + 14.0, w - 2.0 * PAD, 20.0);
    header(c, row, logo, meters, now);
    row.y = panel.y + HEAD;
    for part in parts {
        row.h = part.height();
        part.draw(c, row, now);
        row.y += row.h;
    }
}
