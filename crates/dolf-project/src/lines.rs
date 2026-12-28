//! Counts the lines that were added and removed between two texts.

use gix_imara_diff::{Algorithm, Diff, InternedInput};

use crate::error::{Error, Result};

/// Lines of both texts, without the ones they start and end with alike. Comparing them cannot be
/// cancelled: this many take under half a second.
const MAX_LINES: u32 = 200_000;
/// The same for the algorithms that git does not use by default, whose time may grow with the
/// square of the lines: the settings of a hostile repository can ask for one.
const MAX_LINES_OTHERS: u32 = 20_000;

/// The lines added and removed from `old` to `new`.
pub(crate) fn count(old: &[u8], new: &[u8], algorithm: Algorithm) -> Result<(u32, u32)> {
    let (old, new) = without_same_ends(old, new);
    let (removed, added) = (lines_of(old), lines_of(new));
    if removed == 0 || added == 0 {
        return Ok((added, removed));
    }
    let max = match algorithm {
        Algorithm::Myers => MAX_LINES,
        _ => MAX_LINES_OTHERS,
    };
    if removed.saturating_add(added) > max {
        return Err(Error::TooLong);
    }
    let input = InternedInput::new(old, new);
    let diff = Diff::compute(algorithm, &input);
    Ok((diff.count_additions(), diff.count_removals()))
}

/// How many there are, with a last one without its end.
fn lines_of(text: &[u8]) -> u32 {
    #[allow(clippy::naive_bytecount)] // It is not worth another dependency.
    let ends = text.iter().filter(|b| **b == b'\n').count();
    let open = usize::from(text.last().is_some_and(|b| *b != b'\n'));
    u32::try_from(ends + open).unwrap_or(u32::MAX)
}

/// Both texts without the whole lines that they start and end with alike.
fn without_same_ends<'a>(mut old: &'a [u8], mut new: &'a [u8]) -> (&'a [u8], &'a [u8]) {
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let start = if same == old.len() && same == new.len() {
        same
    } else {
        after_last_end(&old[..same])
    };
    (old, new) = (&old[start..], &new[start..]);
    let pairs = old.iter().rev().zip(new.iter().rev());
    let same = pairs.take_while(|(a, b)| a == b).count();
    // What is alike has to start a line in both.
    let starts_line = |text: &[u8]| same == text.len() || text[text.len() - same - 1] == b'\n';
    let alike = &old[old.len() - same..];
    let end = if starts_line(old) && starts_line(new) {
        same
    } else {
        let first = alike.iter().position(|b| *b == b'\n');
        first.map_or(0, |at| same - at - 1)
    };
    (&old[..old.len() - end], &new[..new.len() - end])
}

fn after_last_end(text: &[u8]) -> usize {
    text.iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |at| at + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn of(old: &str, new: &str) -> (u32, u32) {
        count(old.as_bytes(), new.as_bytes(), Algorithm::Myers).unwrap()
    }

    #[test]
    fn counts_whole_lines() {
        assert_eq!(of("", ""), (0, 0));
        assert_eq!(of("", "a\nb"), (2, 0));
        assert_eq!(of("a\nb\n", ""), (0, 2));
        assert_eq!(of("a\nb\nc\n", "a\nx\nc\n"), (1, 1));
        assert_eq!(of("a\nb\n", "a\nb"), (1, 1));
        assert_eq!(of("a\r\n", "a\n"), (1, 1));
        assert_eq!(of("xa\n", "a\n"), (1, 1));
        assert_eq!(of("a\na\n", "a\na\na\n"), (1, 0));
    }

    #[test]
    fn too_many_lines_are_not_compared_unless_only_one_side_has_them() {
        let many = "x\n".repeat(MAX_LINES as usize + 1);
        let other = "y\n".repeat(2);
        assert_eq!(of(&many, ""), (0, MAX_LINES + 1));
        assert_eq!(of(&many, &format!("{many}y\n")), (1, 0));
        let by = |algorithm| count(many.as_bytes(), other.as_bytes(), algorithm);
        assert_eq!(by(Algorithm::Myers), Err(Error::TooLong));
        let fewer = "x\n".repeat(MAX_LINES_OTHERS as usize);
        for algorithm in [Algorithm::MyersMinimal, Algorithm::Histogram] {
            let count = count(fewer.as_bytes(), other.as_bytes(), algorithm);
            assert_eq!(count, Err(Error::TooLong));
        }
    }

    proptest! {
        #[test]
        fn same_ends_never_change_the_balance(old in "[ab\n]{0,30}", new in "[ab\n]{0,30}") {
            let (added, removed) = of(&old, &new);
            let all = |t: &str| i64::from(lines_of(t.as_bytes()));
            prop_assert_eq!(i64::from(added) - i64::from(removed), all(&new) - all(&old));
            prop_assert_eq!(old == new, (added, removed) == (0, 0));
        }
    }
}
