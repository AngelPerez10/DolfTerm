use super::*;
use crate::chrome::recorder::{Op, RecordingCanvas};
use crate::chrome::theme::DONE_GREEN;

const HOUR: i64 = 3600;
const WEEK: i64 = 7 * DAY;
const START: i64 = 1_800_000_000;

/// Read once, `gone` seconds after the window began on a Thursday at noon.
fn pace(gone: i64, used: u32) -> Pace {
    Pace {
        starts_at: START,
        resets_at: START + WEEK,
        midnight: START + 12 * HOUR,
        weekday: 4,
        points: vec![(START + gone, used)],
    }
}

#[test]
fn the_same_pace_says_how_the_week_ends() {
    let outlook = |gone, used| pace(gone, used).outlook(START + gone);
    assert_eq!(outlook(TOO_EARLY - 1, 10), Outlook::TooEarly);
    assert_eq!(outlook(TOO_EARLY, 10), Outlook::Lasts(280));
    assert_eq!(outlook(WEEK / 2, 0), Outlook::Lasts(0));
    assert_eq!(outlook(WEEK / 2, 499), Outlook::Lasts(998));
    assert_eq!(outlook(WEEK / 2, 500), Outlook::RunsOut(0));
    assert_eq!(outlook(2 * DAY, 500), Outlook::RunsOut(3 * DAY));
    assert_eq!(outlook(DAY, 1000), Outlook::Spent);
    assert_eq!(outlook(DAY, 1200), Outlook::Spent);
    // A clock that went back or ahead.
    assert_eq!(outlook(-DAY, 100), Outlook::TooEarly);
    assert_eq!(outlook(WEEK + 1, 100), Outlook::TooEarly);
    let mut none = pace(DAY, 0);
    none.points.clear();
    assert_eq!(none.outlook(START), Outlook::TooEarly);
}

#[test]
fn it_is_said_in_words() {
    for (outlook, words) in [
        (Outlook::TooEarly, "Too early to tell the pace"),
        (Outlook::Lasts(48), "At this pace, 5% used by the reset"),
        (Outlook::RunsOut(3599), "At this pace, it just lasts"),
        (
            Outlook::RunsOut(3600),
            "At this pace, it runs out 1 hour early",
        ),
        (
            Outlook::RunsOut(DAY - 1),
            "At this pace, it runs out 23 hours early",
        ),
        (
            Outlook::RunsOut(DAY),
            "At this pace, it runs out 1 day early",
        ),
        (
            Outlook::RunsOut(3 * DAY),
            "At this pace, it runs out 3 days early",
        ),
        (Outlook::Spent, "Nothing left until the reset"),
    ] {
        assert_eq!(say(outlook), words);
    }
}

fn drawn(pace: &Pace, now: i64) -> RecordingCanvas {
    let mut c = RecordingCanvas::new(1.0);
    draw(
        &mut c,
        rect(20.0, 50.0, 280.0, HEIGHT),
        pace,
        DONE_GREEN,
        now,
    );
    c
}

#[test]
fn each_day_has_its_letter_and_today_stands_out() {
    let now = START + 2 * DAY;
    let c = drawn(&pace(2 * DAY, 100), now);
    let letters: Vec<_> = c
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Text { s, c, .. } if s.len() == 1 => Some((s.as_str(), *c == TEXT)),
            _ => None,
        })
        .collect();
    // Half a Thursday at each end.
    let days = ["T", "F", "S", "S", "M", "T", "W", "T"];
    let want: Vec<_> = days.iter().enumerate().map(|(i, &d)| (d, i == 2)).collect();
    assert_eq!(letters, want);
}

#[test]
fn everything_stays_in_its_place_whatever_it_is_given() {
    let mut odd = pace(DAY, 10_000);
    odd.points = vec![(START - DAY, 5), (START, 2_000), (START + 2 * WEEK, 10_000)];
    let mut upside_down = pace(DAY, 10);
    upside_down.resets_at = START - DAY;
    let mut far = pace(DAY, 10);
    far.midnight = i64::MAX / 4;
    for pace in [
        pace(0, 0),
        pace(WEEK, 999),
        pace(DAY, 1),
        odd,
        upside_down,
        far,
    ] {
        let c = drawn(&pace, START + DAY);
        for op in &c.ops {
            let (x, y) = match op {
                Op::Line { from, to, .. } => (from.0.max(to.0), from.1.max(to.1)),
                Op::Text { r, .. } | Op::FillRoundRect { r, .. } => (r.x + r.w, r.y + r.h),
                _ => continue,
            };
            assert!(x <= 302.0 && y <= 50.0 + HEIGHT, "{op:?}");
        }
    }
}

/// What was spent since an old reading is not known: nothing is foretold from it.
#[test]
fn an_old_reading_foretells_nothing() {
    let read = pace(2 * DAY, 500);
    let at = START + 2 * DAY;
    assert_eq!(read.outlook(at + TOO_OLD), Outlook::RunsOut(3 * DAY));
    assert_eq!(read.outlook(at + 4 * DAY), Outlook::TooOld(4 * DAY));
    assert_eq!(say(Outlook::TooOld(4 * DAY)), "Last read 4 days ago");
}

/// The plan may start again before its time: the pace is the one since then.
#[test]
fn the_pace_is_measured_from_the_last_time_it_began() {
    let mut again = pace(DAY, 400);
    again.points.extend([
        (START + 3 * DAY, 800),
        (START + 4 * DAY, 0),
        (START + 5 * DAY, 100),
    ]);
    assert_eq!(again.outlook(START + 5 * DAY), Outlook::Lasts(300));
    again.points.pop();
    assert_eq!(again.outlook(START + 4 * DAY), Outlook::TooEarly);
}

#[test]
fn days_without_a_reading_are_drawn_as_unknown() {
    let solid = |p: &Pace| {
        let ops = drawn(p, START + 3 * DAY).ops;
        let is = |op: &&Op| matches!(op, Op::Line { width, .. } if *width > 1.0);
        ops.iter().filter(is).count()
    };
    assert_eq!(solid(&pace(DAY, 100)), 1);
    assert_eq!(solid(&pace(3 * DAY, 100)), 0);
}
