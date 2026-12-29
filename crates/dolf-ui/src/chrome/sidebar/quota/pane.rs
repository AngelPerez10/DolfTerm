//! A compact account-level readout under the terminal grid, never over a cell.

use dolf_render::{Align, Canvas, LogoId, RectF, TextStyle};

use super::{Meters, fraction, label, left, percentage, spent_color};
use crate::chrome::theme::{BAR_BORDER, BG, LABEL, LIMIT_HIGH, TEXT, TEXT_SECONDARY};
use crate::views::usage::{UsageLimit, format_tokens};

/// Reserved in whole device pixels by the pane layout.
pub const PANE_HEIGHT: u32 = 34;
/// Minimum width that can show two abbreviated readings side by side.
pub const PANE_WIDTH: u16 = 224;

impl Meters {
    /// Only current plan windows can appear in an ordinary shell.
    #[must_use]
    pub fn has_plan(&self, now: i64) -> bool {
        self.agents.iter().any(|m| m.primary(now).is_some())
    }

    /// Whether the agent has anything to show in the terminal, including real
    /// zero-percent windows but excluding empty, unavailable or expired readings.
    #[must_use]
    pub fn has_usage(&self, logo: LogoId, now: i64) -> bool {
        self.get(logo)
            .is_some_and(|m| m.primary(now).is_some() || m.total.total() > 0)
    }
}

fn limit(c: &mut dyn Canvas, r: RectF, q: &UsageLimit) {
    let style = TextStyle::Small;
    let reset = q.when();
    let value = format!("{} left", percentage(left(q.used_permille)));
    let period_w = c.measure(&q.window, style);
    let amount_w = c.measure(&value, style);
    let mut end = r.x + r.w;
    let reset_w = c.measure(&reset, style);
    if r.w >= period_w + amount_w + reset_w + 102.0 {
        end -= reset_w;
        c.text(
            RectF {
                x: end,
                w: reset_w,
                ..r
            },
            &reset,
            style,
            TEXT_SECONDARY,
            Align::End,
        );
        end -= 16.0;
    }
    end -= amount_w;
    c.text(
        RectF {
            x: end,
            w: amount_w,
            ..r
        },
        &value,
        style,
        if q.is_high() { LIMIT_HIGH } else { TEXT },
        Align::End,
    );
    end -= 10.0;
    let width = (end - r.x - period_w - 10.0).min(112.0);
    if width >= 42.0 {
        let rail = RectF {
            x: end - width,
            y: r.y + r.h / 2.0 - 2.0,
            w: width,
            h: 4.0,
        };
        c.fill_round_rect(rail, 2.0, BAR_BORDER);
        let left = left(q.used_permille);
        if left > 0 {
            let w = (width * fraction(left)).max(1.0);
            c.fill_round_rect(RectF { w, ..rail }, (w / 2.0).min(2.0), spent_color(q));
        }
        end -= width + 10.0;
    }
    c.text(
        RectF {
            w: (end - r.x).max(0.0),
            ..r
        },
        &q.window,
        style,
        TEXT_SECONDARY,
        Align::End,
    );
}

fn draw_pane_usage(c: &mut dyn Canvas, r: RectF, logo: LogoId, meters: &Meters, now: i64) {
    if r.w < f32::from(PANE_WIDTH) - 0.5 || r.h < 28.0 || !meters.has_usage(logo, now) {
        return;
    }
    let Some(info) = meters.get(logo) else { return };
    let name = label(logo, Some(info));
    let style = TextStyle::Small;
    c.fill_rect(r, BG);
    c.fill_rect(
        RectF {
            x: r.x + 12.0,
            w: r.w - 24.0,
            h: 1.0,
            ..r
        },
        BAR_BORDER,
    );
    c.logo(
        logo,
        RectF {
            x: r.x + 14.0,
            y: r.y + r.h / 2.0 - 7.0,
            w: 14.0,
            h: 14.0,
        },
    );
    let name_w = c.measure(name, style);
    let mut details = RectF {
        x: r.x + 38.0,
        w: r.w - 52.0,
        ..r
    };
    if details.w > name_w + 158.0 {
        c.text(
            RectF {
                w: name_w,
                ..details
            },
            name,
            style,
            TEXT,
            Align::Start,
        );
        details.x += name_w + 14.0;
        details.w -= name_w + 14.0;
    }
    if let Some(q) = info.primary(now) {
        limit(c, details, q);
    } else {
        let totals = info.total;
        let long = format!(
            "7 days   ·   {} input   ·   {} output",
            format_tokens(totals.input),
            format_tokens(totals.output)
        );
        let text = if c.measure(&long, style) <= details.w {
            long
        } else {
            format!("7 days   ·   {} tokens", format_tokens(totals.total()))
        };
        c.text(details, &text, style, LABEL, Align::End);
    }
}

/// A shell with no known limits keeps every row of its terminal.
fn draw_plan_strip(c: &mut dyn Canvas, r: RectF, meters: &Meters, now: i64) {
    if r.w < f32::from(PANE_WIDTH) - 0.5 || r.h < 28.0 {
        return;
    }
    let mut active = meters
        .agents
        .iter()
        .filter_map(|m| m.primary(now).map(|q| (m, q)));
    let Some(first) = active.next() else {
        return;
    };
    let Some(second) = active.next() else {
        draw_pane_usage(c, r, first.0.logo, meters, now);
        return;
    };
    let half = (r.w / 2.0).floor();
    c.fill_rect(r, BG);
    c.fill_rect(
        RectF {
            x: r.x + 12.0,
            w: r.w - 24.0,
            h: 1.0,
            ..r
        },
        BAR_BORDER,
    );
    for (from, (meter, q)) in [(r.x, first), (r.x + half, second)] {
        c.logo(
            meter.logo,
            RectF {
                x: from + 12.0,
                y: r.y + r.h / 2.0 - 7.0,
                w: 14.0,
                h: 14.0,
            },
        );
        let mut content = RectF {
            x: from + 34.0,
            w: half - 46.0,
            ..r
        };
        if half >= 300.0 {
            let name = label(meter.logo, Some(meter));
            let w = c.measure(name, TextStyle::Small);
            c.text(
                RectF { w, ..content },
                name,
                TextStyle::Small,
                TEXT,
                Align::Start,
            );
            content.x += w + 14.0;
            content.w -= w + 14.0;
        }
        if content.w >= 142.0 {
            limit(c, content, q);
        } else {
            let period = if q.window == "weekly" { "7d" } else { "5h" };
            let text = format!("{period}  {}", percentage(left(q.used_permille)));
            c.text(content, &text, TextStyle::Small, LABEL, Align::Start);
        }
    }
    c.fill_rect(
        RectF {
            x: r.x + half,
            y: r.y + 9.0,
            w: 1.0,
            h: r.h - 18.0,
        },
        BAR_BORDER,
    );
}

/// Which data a reserved strip presents. No synthetic sessions are needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneUsage {
    Plan,
    Agent(LogoId),
}

impl PaneUsage {
    /// Draw within the reserved area, preserving the terminal grid and its padding.
    pub fn draw(self, c: &mut dyn Canvas, area: RectF, meters: &Meters, now: i64) {
        match self {
            Self::Plan => draw_plan_strip(c, area, meters, now),
            Self::Agent(logo) => draw_pane_usage(c, area, logo, meters, now),
        }
    }
}
