//! Cuts a file of attributes in parts that `gix` compares with a path in little time.
//!
//! `gix-glob` tries what follows each `**/` twice, so its time doubles with every one: with 26
//! in a line, one path takes 12 seconds. It cannot be cancelled either. Here a pattern that may
//! be slow is refused, and the others are grouped so that the clock is looked at in between.
//! The slowest part found by a search over the patterns that are left takes some 20 ms.

use gix_attributes::glob::Pattern;
use gix_attributes::parse::Kind;

use crate::error::{Error, Result};

/// Git ignores a line from this length on (`ATTR_MAX_LINE_LENGTH`).
const MAX_LINE: usize = 2048;
/// Longest path that is compared: the time grows with the square of its length.
pub(super) const MAX_PATH: usize = 1024;
/// The rest are the limits of a pattern with wildcards.
const MAX_PATTERN: usize = 256;
const MAX_DOUBLE_STARS: usize = 4;
const MAX_WILDCARDS: usize = 32;
/// `[:`, which makes `gix` go back to read the same again.
const MAX_CLASSES: usize = 4;
/// Work of one part, in the unit of [`work`].
const MAX_WORK: usize = 2048;

/// The lines of `text` that git would read, in parts and in order. The error is that one of
/// them has a pattern that may be slow.
pub(super) fn parts(text: &[u8]) -> Result<Vec<Vec<u8>>> {
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    let mut parts = Vec::new();
    let mut left = 0;
    for line in text.split(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.len() >= MAX_LINE {
            continue;
        }
        let work = line.len() + 1 + work(line)?;
        if work > left || parts.is_empty() {
            left = MAX_WORK.max(work);
            parts.push(Vec::new());
        }
        left -= work;
        if let Some(part) = parts.last_mut() {
            // Before the line and not after it: `gix` would drop a mark of order of bytes from
            // the start of a part.
            part.push(b'\n');
            part.extend_from_slice(line);
        }
    }
    Ok(parts)
}

/// How long it takes to compare the pattern of `line` with a path, more or less.
fn work(line: &[u8]) -> Result<usize> {
    match gix_attributes::parse(line).next() {
        Some(Ok((Kind::Pattern(pattern), ..))) => work_of(&pattern),
        // A macro, a comment or something wrong: there is nothing to compare.
        _ => Ok(0),
    }
}

fn work_of(pattern: &Pattern) -> Result<usize> {
    let text: &[u8] = &pattern.text;
    if pattern.first_wildcard_pos.is_none() {
        return Ok(0);
    }
    let stars = || text.chunk_by(|a, b| a == b).filter(|run| run[0] == b'*');
    let double = stars().filter(|run| run.len() > 1).count();
    let other = text.iter().filter(|b| matches!(b, b'?' | b'[')).count();
    let classes = text.windows(2).filter(|two| two == b"[:").count();
    let is_slow = text.len() > MAX_PATTERN
        || double > MAX_DOUBLE_STARS
        || stars().count() + other > MAX_WILDCARDS
        || classes > MAX_CLASSES;
    if is_slow {
        return Err(Error::TooLong);
    }
    Ok(((64 + text.len()) * (1 + classes)) << double)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_that_git_reads_is_in_some_part() {
        assert_eq!(parts(b""), Ok(vec![b"\n".to_vec()]));
        let short = b"\xef\xbb\xbf# x\r\n* text\n\n*.a -text";
        let expected = b"\n# x\n* text\n\n*.a -text".to_vec();
        assert_eq!(parts(short), Ok(vec![expected]));

        let lines: Vec<_> = (0..500).map(|n| format!("*.{n} text")).collect();
        let parts = parts(lines.join("\n").as_bytes()).unwrap();
        assert!((10..=50).contains(&parts.len()), "{}", parts.len());
        let whole = parts.concat();
        assert_eq!(whole, format!("\n{}", lines.join("\n")).as_bytes());
    }

    #[test]
    fn a_line_that_git_ignores_is_not_there() {
        let line = |len: usize| format!("a{}text", " ".repeat(len - 5));
        let text = format!("{}\n{}\r\nb text\n", line(MAX_LINE), line(MAX_LINE - 1));
        let read = parts(text.as_bytes()).unwrap().concat();
        assert!(read == format!("\n{}\nb text\n", line(MAX_LINE - 1)).as_bytes());
        // Not even if its pattern is slow.
        let slow = format!("{}b text{}", "**/a/".repeat(30), " ".repeat(MAX_LINE));
        assert!(parts(slow.as_bytes()).is_ok());
    }

    #[test]
    fn what_may_be_slow_is_refused() {
        for (pattern, fine) in [
            ("a".repeat(2000), true),
            (format!("*{}", "a".repeat(MAX_PATTERN - 1)), true),
            (format!("*{}", "a".repeat(MAX_PATTERN)), false),
            (format!("{}b", "**/a/".repeat(4)), true),
            (format!("{}b", "**/a/".repeat(5)), false),
            (format!("{}b", "***/a/".repeat(5)), false),
            (format!("\"{}b c\"", "**/a/".repeat(5)), false),
            (format!("{}b", "*a".repeat(32)), true),
            (format!("{}b", "*a".repeat(33)), false),
            (format!("*.{}", "[aA]".repeat(31)), true),
            (format!("*.{}", "[aA]".repeat(32)), false),
            (format!("*{}]", "[:".repeat(5)), false),
            ("*.[[:alpha:]][[:digit:]]".to_owned(), true),
        ] {
            let text = format!("x text\n{pattern} text\n");
            assert_eq!(parts(text.as_bytes()).is_ok(), fine, "{pattern}");
        }
    }
}
