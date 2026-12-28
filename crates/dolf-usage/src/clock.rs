//! Timestamps of the logs, and the local day and hour they fall in.

use dolf_platform::time::utc_offset_minutes;

const DAY_SECS: i64 = 86_400;
/// 2020-01-01: no agent existed before, so an older timestamp is a broken record.
const EARLIEST_MS: i64 = 1_577_836_800_000;
/// Room for a clock that was ahead when the record was written.
const FUTURE_SLACK_MS: i64 = DAY_SECS * 1000;

/// An hour of a local day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Slot {
    /// Days since 1970-01-01, in local time.
    pub(crate) day: i32,
    pub(crate) hour: u8,
}

/// A local date and time, to the minute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    /// Days since 1970-01-01.
    pub day: i32,
    /// 0 to 23.
    pub hour: u8,
    /// 0 to 59.
    pub minute: u8,
}

/// The day of the week of a day since 1970-01-01; 0 is Monday.
#[must_use]
pub fn weekday_of(day: i32) -> u8 {
    // 1970-01-01 was a Thursday.
    u8::try_from((i64::from(day) + 3).rem_euclid(7)).unwrap_or(0)
}

/// Year, month (1 to 12) and day of the month of a day since 1970-01-01.
#[must_use]
pub fn date_of(day: i32) -> (i32, u8, u8) {
    // The inverse of `days_from_civil`, by the same author.
    let z = i64::from(day) + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    // Its years start in March.
    let y = yoe + z.div_euclid(146_097) * 400 + i64::from(m <= 2);
    (
        i32::try_from(y).unwrap_or(1970),
        u8::try_from(m).unwrap_or(1),
        u8::try_from(d).unwrap_or(1),
    )
}

/// Days from 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Milliseconds since 1970 of `YYYY-MM-DDTHH:MM:SS[.fff…](Z|±HH:MM)`, the form both agents
/// write. `None` for anything else.
pub(crate) fn parse_iso_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let num = |from: usize, len: usize| -> Option<i64> {
        let digits = b.get(from..from + len)?;
        digits.iter().try_fold(0_i64, |n, c| {
            c.is_ascii_digit().then(|| n * 10 + i64::from(c - b'0'))
        })
    };
    let is = |at: usize, c: u8| b.get(at) == Some(&c);
    if !(is(4, b'-') && is(7, b'-') && is(10, b'T') && is(13, b':') && is(16, b':')) {
        return None;
    }
    let (year, month, day) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    let (hour, min, sec) = (num(11, 2)?, num(14, 2)?, num(17, 2)?);
    // 60 is a leap second.
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    let mut at = 19;
    let mut millis = 0;
    if is(at, b'.') {
        at += 1;
        let start = at;
        while b.get(at).is_some_and(u8::is_ascii_digit) {
            if at < start + 3 {
                millis = millis * 10 + i64::from(b[at] - b'0');
            }
            at += 1;
        }
        let digits = at - start;
        if digits == 0 {
            return None;
        }
        for _ in digits..3 {
            millis *= 10;
        }
    }
    let offset_min = match b.get(at)? {
        b'Z' if b.len() == at + 1 => 0,
        sign @ (b'+' | b'-') if b.len() == at + 6 && is(at + 3, b':') => {
            let offset = num(at + 1, 2)? * 60 + num(at + 4, 2)?;
            if *sign == b'-' { -offset } else { offset }
        }
        _ => return None,
    };
    let secs =
        days_from_civil(year, month, day) * DAY_SECS + hour * 3600 + (min - offset_min) * 60 + sec;
    Some(secs * 1000 + millis)
}

/// Turns instants into local days and hours, asking Windows for the offset once per quarter of
/// an hour of UTC (no zone changes its offset at any other moment).
#[derive(Debug)]
pub struct LocalClock {
    offset_minutes: fn(i64) -> Option<i32>,
    now_ms: i64,
    last: Option<(i64, i64)>,
}

impl LocalClock {
    /// The user's time zone, with `now_ms` (Unix milliseconds) as the present.
    #[must_use]
    pub fn system(now_ms: i64) -> Self {
        Self::with_offset(now_ms, utc_offset_minutes)
    }

    /// A clock with its own rule for the minutes to add to UTC at a Unix second.
    #[must_use]
    pub fn with_offset(now_ms: i64, offset_minutes: fn(i64) -> Option<i32>) -> Self {
        Self {
            offset_minutes,
            now_ms,
            last: None,
        }
    }

    /// The present, in Unix milliseconds.
    #[must_use]
    pub fn now_ms(&self) -> i64 {
        self.now_ms
    }

    /// The local date and time of an instant in Unix milliseconds.
    pub fn local(&mut self, at_ms: i64) -> LocalTime {
        let secs = at_ms.div_euclid(1000);
        let quarter = secs.div_euclid(900);
        let offset = match self.last {
            Some((q, offset)) if q == quarter => offset,
            _ => {
                let minutes = (self.offset_minutes)(secs).unwrap_or(0);
                let offset = i64::from(minutes) * 60;
                self.last = Some((quarter, offset));
                offset
            }
        };
        let local = secs + offset;
        let second = local.rem_euclid(DAY_SECS);
        LocalTime {
            day: i32::try_from(local.div_euclid(DAY_SECS)).unwrap_or(0),
            hour: u8::try_from(second / 3600).unwrap_or(0),
            minute: u8::try_from(second % 3600 / 60).unwrap_or(0),
        }
    }

    /// The local hour of `at_ms`; `None` for a time before the agents existed or in the future.
    pub(crate) fn slot(&mut self, at_ms: i64) -> Option<Slot> {
        let latest = self.now_ms.saturating_add(FUTURE_SLACK_MS);
        (EARLIEST_MS..=latest)
            .contains(&at_ms)
            .then(|| self.local(at_ms))
            .map(|t| Slot {
                day: t.day,
                hour: t.hour,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_480_436_045;

    #[test]
    fn iso_timestamps_of_both_agents_parse() {
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso_ms("2026-12-28T17:53:56.045Z"), Some(NOW));
        assert_eq!(parse_iso_ms("2026-12-28T17:53:56Z"), Some(NOW - 45));
        assert_eq!(parse_iso_ms("2026-12-28T17:53:56.0459999Z"), Some(NOW));
        assert_eq!(parse_iso_ms("2026-12-28T17:53:56.0Z"), Some(NOW - 45));
        assert_eq!(parse_iso_ms("2026-12-28T11:53:56.045-06:00"), Some(NOW));
        assert_eq!(parse_iso_ms("2026-12-28T23:23:56.045+05:30"), Some(NOW));
        // A leap day.
        assert_eq!(
            parse_iso_ms("2028-02-29T00:00:00Z").unwrap() + 86_400_000,
            parse_iso_ms("2028-03-01T00:00:00Z").unwrap()
        );
    }

    #[test]
    fn anything_else_is_rejected() {
        for bad in [
            "",
            "2026-12-28",
            "2026-12-28 17:53:56Z",
            "2026-12-28T17:53:56",
            "2026-13-28T17:53:56Z",
            "2026-12-32T17:53:56Z",
            "2026-12-28T24:00:00Z",
            "2026-12-28T17:53:56.Z",
            "2026-12-28T17:53:56Zjunk",
            "2026-12-28T17:53:56+5:30",
            "ñ026-12-28T17:53:56Z",
        ] {
            assert_eq!(parse_iso_ms(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn slots_are_local() {
        // 17:53 UTC is 11:53 at UTC-6 and 23:23 at UTC+5:30.
        let day = i32::try_from(NOW / 86_400_000).unwrap();
        let mut west = LocalClock::with_offset(NOW, |_| Some(-360));
        assert_eq!(west.slot(NOW), Some(Slot { day, hour: 11 }));
        let mut east = LocalClock::with_offset(NOW, |_| Some(330));
        assert_eq!(east.slot(NOW), Some(Slot { day, hour: 23 }));
        // Past midnight there: the next day.
        let later = NOW + 3_600_000;
        assert_eq!(
            east.slot(later),
            Some(Slot {
                day: day + 1,
                hour: 0
            })
        );
        let at = |hour, minute| LocalTime { day, hour, minute };
        assert_eq!(west.local(NOW), at(11, 53));
        assert_eq!(east.local(NOW), at(23, 23));
    }

    #[test]
    fn the_offset_follows_daylight_saving() {
        // UTC-5 from 08:00 UTC of the day, UTC-6 before.
        let mut c = LocalClock::with_offset(NOW, |secs| {
            let before = secs.rem_euclid(86_400) < 8 * 3600;
            Some(if before { -360 } else { -300 })
        });
        let midnight = NOW - NOW.rem_euclid(86_400_000);
        assert_eq!(c.slot(midnight + 7 * 3_600_000).unwrap().hour, 1);
        assert_eq!(c.slot(midnight + 8 * 3_600_000).unwrap().hour, 3);
    }

    #[test]
    fn impossible_times_have_no_slot() {
        let mut c = LocalClock::with_offset(NOW, |_| Some(0));
        assert_eq!(c.slot(0), None);
        assert_eq!(c.slot(NOW + 2 * 86_400_000), None);
        assert_eq!(c.slot(i64::MAX), None);
        assert_eq!(c.slot(i64::MIN), None);
        assert!(c.slot(NOW + 3_600_000).is_some(), "a clock slightly ahead");
    }

    #[test]
    fn days_go_back_to_their_date() {
        assert_eq!(date_of(0), (1970, 1, 1));
        assert_eq!(date_of(-1), (1969, 12, 31));
        for (y, m, d) in [
            (2000, 2, 29),
            (2024, 2, 29),
            (2026, 1, 1),
            (2026, 3, 1),
            (2026, 12, 31),
            (2100, 2, 28),
            (2100, 3, 1),
        ] {
            let day = days_from_civil(i64::from(y), i64::from(m), i64::from(d));
            assert_eq!(date_of(i32::try_from(day).unwrap()), (y, m, d));
        }
    }

    #[test]
    fn weekdays_start_on_monday() {
        // 1970-01-01 was a Thursday, 2026-12-28 a Monday.
        assert_eq!(weekday_of(0), 3);
        assert_eq!(weekday_of(i32::try_from(NOW / 86_400_000).unwrap()), 0);
        assert_eq!(weekday_of(-4), 6);
    }
}
