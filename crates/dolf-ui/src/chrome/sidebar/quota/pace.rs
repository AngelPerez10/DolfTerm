//! How the spending of a week goes, and where it ends if it goes on like that.

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};

use super::card::{rect, rule};
use super::fraction;
use crate::chrome::theme::{BAR_BORDER, METER_BG, METER_STROKE, MINI_BAR, TEXT, TEXT_SECONDARY};
use crate::views::usage::WEEKDAYS;

pub(super) const HEIGHT: f32 = 132.0;
const CHART: f32 = 78.0;
const DAY: i64 = 24 * 3600;
/// With less than this of the week gone, a task more or less changes everything.
const TOO_EARLY: i64 = 6 * 3600;
/// A forecast from an older reading would leave out what was spent, or not, since then.
const TOO_OLD: i64 = 12 * 3600;
/// Longer than this without a reading is drawn as what it is: unknown.
const GAP: i64 = DAY;
/// Spending that goes down this much, in thousandths, began again before its time.
const FALL: u32 = 50;
/// Narrowest part of a day that has its letter.
const LETTER_W: f32 = 14.0;

/// The readings of a weekly plan since its window began. Times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pace {
    pub starts_at: i64,
    pub resets_at: i64,
    /// The first local midnight after `starts_at`, and the day that begins then: 0 is Monday.
    pub midnight: i64,
    pub weekday: u8,
    /// When each one was read, and what was spent, in thousandths; the oldest first.
    pub points: Vec<(i64, u32)>,
}

/// Where the week ends at the same pace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outlook {
    TooEarly,
    /// The last reading is this many seconds old.
    TooOld(i64),
    /// What will be spent by the reset, in thousandths.
    Lasts(u32),
    /// It runs out this many seconds before the reset.
    RunsOut(i64),
    /// Nothing is left now.
    Spent,
}

impl Pace {
    /// `at` from 0, the start of the window, to 1, its end.
    fn along(&self, at: i64) -> f32 {
        let whole = (self.resets_at - self.starts_at).max(1);
        let gone = (at - self.starts_at).clamp(0, whole);
        fraction(u32::try_from(gone * 1000 / whole).unwrap_or(1000))
    }

    /// Since when it is spending: the beginning of the window, or the last time it began again.
    fn base(&self) -> (i64, u32) {
        let falls = self.points.windows(2).rev();
        let mut falls = falls.filter(|w| w[0].1 >= w[1].1.saturating_add(FALL));
        falls.next().map_or((self.starts_at, 0), |w| w[1])
    }

    pub(super) fn outlook(&self, now: i64) -> Outlook {
        let Some(&(at, used)) = self.points.last() else {
            return Outlook::TooEarly;
        };
        if used >= 1000 {
            return Outlook::Spent;
        }
        let (since, before) = self.base();
        let (gone, rest) = (at - since, self.resets_at - at);
        if gone < TOO_EARLY || rest < 0 {
            return Outlook::TooEarly;
        }
        if now - at > TOO_OLD {
            return Outlook::TooOld(now - at);
        }
        let (used, spent) = (i64::from(used), i64::from(used.saturating_sub(before)));
        let end = used + spent * rest / gone;
        if end < 1000 {
            Outlook::Lasts(u32::try_from(end).unwrap_or_default())
        } else {
            Outlook::RunsOut((rest - gone * (1000 - used) / spent.max(1)).max(0))
        }
    }
}

/// "2 days", "1 day", "5 hours".
fn span(secs: i64) -> String {
    let (n, unit) = if secs >= DAY {
        (secs / DAY, "day")
    } else {
        ((secs / 3600).max(1), "hour")
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

fn say(outlook: Outlook) -> String {
    match outlook {
        Outlook::TooEarly => "Too early to tell the pace".to_owned(),
        Outlook::TooOld(ago) => format!("Last read {} ago", span(ago)),
        Outlook::Lasts(used) => {
            // Whole: a forecast has no tenths.
            format!("At this pace, {}% used by the reset", (used + 5) / 10)
        }
        Outlook::RunsOut(before) if before < 3600 => "At this pace, it just lasts".to_owned(),
        Outlook::RunsOut(before) => format!("At this pace, it runs out {} early", span(before)),
        Outlook::Spent => "Nothing left until the reset".to_owned(),
    }
}

/// A line of dashes `on` long and `off` apart.
fn dashes(
    c: &mut dyn Canvas,
    (from, to): ((f32, f32), (f32, f32)),
    (on, off): (f32, f32),
    color: Color,
) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let long = dx.hypot(dy);
    let point = |at: f32| (from.0 + dx * at / long, from.1 + dy * at / long);
    let mut at = 0.0;
    while at < long {
        c.line(point(at), point((at + on).min(long)), 1.0, color);
        at += on + off;
    }
}

/// The days, with a line at each midnight and the letter of each one under it.
fn days(c: &mut dyn Canvas, r: RectF, pace: &Pace, now: i64) {
    let bottom = r.y + r.h;
    let mut from = pace.starts_at;
    let mut to = pace.midnight.clamp(from, from + DAY);
    // The day before the one that begins at the first midnight.
    let mut weekday = usize::from(pace.weekday) + 6;
    while from < pace.resets_at {
        let end = to.min(pace.resets_at);
        let (x, next) = (r.x + r.w * pace.along(from), r.x + r.w * pace.along(end));
        if end < pace.resets_at {
            c.line((next, r.y), (next, bottom), 1.0, METER_STROKE);
        }
        if next - x >= LETTER_W {
            let today = (from..end).contains(&now);
            let name = WEEKDAYS[weekday % 7].get(..1).unwrap_or_default();
            c.text(
                rect(x, bottom + 5.0, next - x, 18.0),
                name,
                TextStyle::Small,
                if today { TEXT } else { TEXT_SECONDARY },
                Align::Center,
            );
        }
        (from, to) = (to.max(from + 1), to + DAY);
        weekday += 1;
    }
}

pub(super) fn draw(c: &mut dyn Canvas, r: RectF, pace: &Pace, color: Color, now: i64) {
    let chart = rect(r.x, r.y + 4.0, r.w, CHART);
    let bottom = chart.y + chart.h;
    let at = |(at, used): (i64, u32)| {
        let x = chart.x + chart.w * pace.along(at);
        (x, bottom - chart.h * fraction(used))
    };
    days(c, chart, pace, now);
    let top = ((chart.x, chart.y), (chart.x + chart.w, chart.y));
    dashes(c, top, (3.0, 3.0), BAR_BORDER);
    rule(c, rect(chart.x, bottom, chart.w, 1.0));

    let outlook = pace.outlook(now);
    let last = pace.points.last().copied().unwrap_or((pace.starts_at, 0));
    let end = match outlook {
        Outlook::Lasts(used) => Some((pace.resets_at, used)),
        Outlook::RunsOut(before) => Some((pace.resets_at - before, 1000)),
        Outlook::TooEarly | Outlook::TooOld(_) | Outlook::Spent => None,
    };
    if let Some(end) = end {
        dashes(c, (at(last), at(end)), (1.5, 3.0), MINI_BAR);
    }
    // Every window begins with nothing spent.
    let mut before = (pace.starts_at, 0);
    for &point in &pace.points {
        if point.0 - before.0 > GAP {
            dashes(c, (at(before), at(point)), (3.0, 3.0), color);
        } else {
            c.line(at(before), at(point), 1.5, color);
        }
        before = point;
    }
    let from = at(before);
    let dot = |radius: f32| {
        // Whole inside the chart, also at its ends.
        let x = from.0.clamp(chart.x + 3.0, chart.x + chart.w - 3.0);
        rect(x - radius, from.1 - radius, radius * 2.0, radius * 2.0)
    };
    c.fill_round_rect(dot(4.5), 4.5, METER_BG);
    c.fill_round_rect(dot(3.0), 3.0, color);
    c.text(
        rect(r.x, bottom + 26.0, r.w, 18.0),
        &say(outlook),
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::Start,
    );
}

#[cfg(test)]
mod tests;
