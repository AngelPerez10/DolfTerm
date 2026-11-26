//! Number formatting for Agent usage.

const HOUR_MS: u128 = 3_600_000;

/// `n / d` rounded to the nearest integer (halves up). `d` must not be 0.
fn div_round(n: u128, d: u128) -> u128 {
    (n + d / 2) / d
}

/// Token count with one decimal and a `K`/`M`/`B` suffix: `61_300_000` is `"61.3M"`.
/// Below 1000 the plain number.
#[must_use]
pub fn format_tokens(n: u64) -> String {
    const UNITS: [(u128, char); 3] = [(1_000, 'K'), (1_000_000, 'M'), (1_000_000_000, 'B')];
    let n = u128::from(n);
    // The largest unit that fits, then promoted once if rounding reaches 1000 of it.
    let mut idx = UNITS.iter().rposition(|(u, _)| n >= *u);
    if let Some(i) = idx
        && i + 1 < UNITS.len()
        && div_round(n * 10, UNITS[i].0) >= 10_000
    {
        idx = Some(i + 1);
    }
    match idx {
        None => n.to_string(),
        Some(i) => {
            let (unit, suffix) = UNITS[i];
            let tenths = div_round(n * 10, unit);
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
    fn formats_never_overflow() {
        assert_eq!(format_tokens(u64::MAX), "18446744073.7B");
        assert_eq!(format_count(u64::MAX), "18,446,744,073,709,551,615");
        assert!(format_duration(u64::MAX).ends_with(" h"));
        assert_eq!(format_delta(i32::MIN), "\u{2212}999%");
        assert_eq!(format_delta(i32::MAX), "+999%");
    }
}
