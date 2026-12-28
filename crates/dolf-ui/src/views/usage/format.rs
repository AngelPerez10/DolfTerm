//! Number formatting for Agent usage.

use super::model::Cost;

const HOUR_MS: u128 = 3_600_000;

/// The days of the week, from Monday.
pub const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// `n / d` rounded to the nearest integer (halves up); 0 when `d` is 0.
pub(super) fn div_round(n: u128, d: u128) -> u128 {
    (n + d / 2).checked_div(d).unwrap_or(0)
}

/// Token count with one decimal and a `K`/`M`/`B` suffix: `61_300_000` is `"61.3M"`.
/// Below 1000 the plain number.
#[must_use]
pub fn format_tokens(n: u64) -> String {
    compact(n, div_round)
}

/// [`format_tokens`] with its rounding.
fn compact(n: u64, round: fn(u128, u128) -> u128) -> String {
    const UNITS: [(u128, char); 3] = [(1_000, 'K'), (1_000_000, 'M'), (1_000_000_000, 'B')];
    let n = u128::from(n);
    // The largest unit that fits, then promoted once if rounding reaches 1000 of it.
    let mut idx = UNITS.iter().rposition(|(u, _)| n >= *u);
    if let Some(i) = idx
        && i + 1 < UNITS.len()
        && round(n * 10, UNITS[i].0) >= 10_000
    {
        idx = Some(i + 1);
    }
    match idx {
        None => n.to_string(),
        Some(i) => {
            let (unit, suffix) = UNITS[i];
            let tenths = round(n * 10, unit);
            format!("{}.{}{suffix}", tenths / 10, tenths % 10)
        }
    }
}

/// A count with thousands separators: `1110` is `"1,110"`.
#[must_use]
pub fn format_count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A duration: `"23 min"` below one hour, then `"9.2 h"` below 10 h and `"347 h"` above.
#[must_use]
pub fn format_duration(ms: u64) -> String {
    let ms = u128::from(ms);
    if ms < HOUR_MS {
        return format!("{} min", ms / 60_000);
    }
    let tenths = div_round(ms * 10, HOUR_MS);
    if tenths < 100 {
        format!("{}.{} h", tenths / 10, tenths % 10)
    } else {
        format!("{} h", div_round(ms, HOUR_MS))
    }
}

/// An estimated cost given in billionths of a dollar: `"$12.35"`, `"$1,234"` from a thousand
/// on, `"$1.2M"` from a million on, and `"<$0.01"` below a cent. With turns that have no price
/// it is a minimum, `"\u{2265}$12.35"`, or unknown, `"\u{2014}"`, if none has one.
#[must_use]
pub fn format_cost(c: Cost) -> String {
    const CENT: u128 = 10_000_000;
    let nano = u128::from(c.nano);
    if nano == 0 {
        let none = if c.unpriced > 0 { "\u{2014}" } else { "$0.00" };
        return none.to_owned();
    }
    // A minimum is rounded down: it must hold.
    let (least, round): (&str, fn(u128, u128) -> u128) = if c.unpriced > 0 {
        ("\u{2265}", |n, d| n / d)
    } else {
        ("", div_round)
    };
    let cents = round(nano, CENT);
    if cents == 0 && c.unpriced == 0 {
        return "<$0.01".to_owned();
    }
    let dollars = u64::try_from(round(cents, 100)).unwrap_or(u64::MAX);
    if cents < 100_000 {
        format!("{least}${}.{:02}", cents / 100, cents % 100)
    } else if dollars < 1_000_000 {
        format!("{least}${}", format_count(dollars))
    } else {
        format!("{least}${}", compact(dollars, round))
    }
}

/// A variation: `"+12%"` or `"\u{2212}12%"` (U+2212), capped at +-999.
#[must_use]
pub fn format_delta(p: i32) -> String {
    let p = p.clamp(-999, 999);
    if p < 0 {
        format!("\u{2212}{}%", p.unsigned_abs())
    } else {
        format!("+{p}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_match_the_reference() {
        assert_eq!(format_tokens(11_600_000_000), "11.6B");
        assert_eq!(format_tokens(61_300_000), "61.3M");
        assert_eq!(format_tokens(22_900), "22.9K");
        assert_eq!(format_tokens(950), "950");
        assert_eq!(format_tokens(0), "0");
        assert_eq!(format_tokens(999_950), "1.0M");
        assert_eq!(format_count(1110), "1,110");
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1_234_567), "1,234,567");
        assert_eq!(format_duration(23 * 60_000), "23 min");
        assert_eq!(format_duration(0), "0 min");
        assert_eq!(format_duration(347 * 3_600_000), "347 h");
        assert_eq!(format_duration(33_120_000), "9.2 h");
        assert_eq!(format_duration(3_600_000), "1.0 h");
        assert_eq!(format_delta(12), "+12%");
        assert_eq!(format_delta(0), "+0%");
        assert_eq!(format_delta(-12), "\u{2212}12%");
        assert_eq!(format_delta(5000), "+999%");
        assert_eq!(format_delta(-5000), "\u{2212}999%");
    }

    #[test]
    fn costs_never_look_more_exact_than_they_are() {
        const USD: u64 = 1_000_000_000;
        let priced = |nano| format_cost(Cost { nano, unpriced: 0 });
        assert_eq!(priced(0), "$0.00");
        assert_eq!(priced(USD / 1000), "<$0.01");
        assert_eq!(priced(USD / 100), "$0.01");
        assert_eq!(priced(12_345_000_000), "$12.35");
        assert_eq!(priced(999_994_000_000), "$999.99");
        assert_eq!(priced(999_996_000_000), "$1,000");
        assert_eq!(priced(12_345 * USD), "$12,345");
        assert_eq!(priced(1_234_567 * USD), "$1.2M");
        assert_eq!(priced(u64::MAX), "$18.4B");
        let some = |nano| format_cost(Cost { nano, unpriced: 3 });
        assert_eq!(some(0), "\u{2014}");
        assert_eq!(some(1), "\u{2265}$0.00");
        assert_eq!(some(5_019_999_999), "\u{2265}$5.01");
        assert_eq!(some(1_999_999_999_999), "\u{2265}$1,999");
        assert_eq!(some(1_290_000 * USD), "\u{2265}$1.2M");
        assert_eq!(some(999_999_999 * USD), "\u{2265}$999.9M");
    }

    #[test]
    fn formats_never_overflow() {
        assert_eq!(format_tokens(u64::MAX), "18446744073.7B");
        assert_eq!(format_count(u64::MAX), "18,446,744,073,709,551,615");
        assert!(format_duration(u64::MAX).ends_with(" h"));
        assert_eq!(format_delta(i32::MIN), "\u{2212}999%");
        assert_eq!(format_delta(i32::MAX), "+999%");
    }
}
