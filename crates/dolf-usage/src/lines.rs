//! Reads the lines of a log without ever holding more than one, and without holding at all the
//! ones a look at their first bytes rules out (tool outputs are most of the bytes).

use std::io::{self, BufRead};
use std::sync::atomic::{AtomicBool, Ordering};

/// How much of a line `keep` sees. Enough for every field it looks for.
pub(crate) const HEAD_BYTES: usize = 1024;
/// A longer line is skipped: no record the readers need comes near.
pub(crate) const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

/// Whether the needle occurs in `head`.
pub(crate) fn has(head: &[u8], needle: &str) -> bool {
    memchr::memmem::find(head, needle.as_bytes()).is_some()
}

/// Calls `f` with every line of `r` whose first [`HEAD_BYTES`] pass `keep`, without its line
/// end. The last line needs no line end. Stops early, without an error, when `stop` is set;
/// returns whether it reached the end.
///
/// # Errors
/// Any error of the reader.
pub(crate) fn each_line<R: BufRead>(
    mut r: R,
    stop: &AtomicBool,
    keep: impl Fn(&[u8]) -> bool,
    mut f: impl FnMut(&[u8]),
) -> io::Result<bool> {
    let mut line: Vec<u8> = Vec::new();
    // What to do with the rest of the current line, once its head was seen.
    let mut kept: Option<bool> = None;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let chunk = match r.fill_buf() {
            Ok(chunk) => chunk,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let at_end = chunk.is_empty();
        let end = memchr::memchr(b'\n', chunk);
        let mut part = &chunk[..end.unwrap_or(chunk.len())];
        if kept.is_none() {
            let head = part.len().min(HEAD_BYTES - line.len());
            line.extend_from_slice(&part[..head]);
            part = &part[head..];
            if line.len() == HEAD_BYTES || end.is_some() || at_end {
                kept = Some(keep(&line));
            }
        }
        if kept == Some(true) {
            if line.len() + part.len() > MAX_LINE_BYTES {
                kept = Some(false);
                line = Vec::new();
            } else {
                line.extend_from_slice(part);
            }
        }
        let used = end.map_or(chunk.len(), |e| e + 1);
        r.consume(used);
        if end.is_some() || at_end {
            if kept == Some(true) && !line.is_empty() {
                f(line.strip_suffix(b"\r").unwrap_or(&line));
            }
            line.clear();
            kept = None;
        }
        if at_end {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    fn read(text: &[u8], capacity: usize, keep: impl Fn(&[u8]) -> bool) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let r = BufReader::with_capacity(capacity, text);
        assert!(each_line(r, &AtomicBool::new(false), keep, |l| out.push(l.to_vec())).unwrap());
        out
    }

    #[test]
    fn lines_do_not_depend_on_the_buffer_size() {
        let long = "x".repeat(5000);
        let text = format!("one\r\n\ntwo\n{long}\nlast without end");
        for capacity in [1, 2, 7, 1023, 1024, 1025, 8192] {
            let lines = read(text.as_bytes(), capacity, |_| true);
            let expected: Vec<Vec<u8>> = ["one", "two", &long, "last without end"]
                .iter()
                .map(|s| s.as_bytes().to_vec())
                .collect();
            assert_eq!(lines, expected, "capacity {capacity}");
        }
    }

    #[test]
    fn a_dropped_line_is_judged_by_its_head_only() {
        let far = format!("{}needle", "x".repeat(HEAD_BYTES));
        let text = format!("needle here\n{far}\nno\n");
        for capacity in [3, 4096] {
            let lines = read(text.as_bytes(), capacity, |h| {
                assert!(h.len() <= HEAD_BYTES);
                has(h, "needle")
            });
            assert_eq!(lines, vec![b"needle here".to_vec()]);
        }
    }

    #[test]
    fn an_oversized_line_is_skipped_and_the_next_one_read() {
        let mut text = vec![b'a'; MAX_LINE_BYTES + 1];
        text.extend_from_slice(b"\nnext\n");
        assert_eq!(read(&text, 65_536, |_| true), vec![b"next".to_vec()]);
        let mut fits = vec![b'a'; MAX_LINE_BYTES];
        fits.push(b'\n');
        assert_eq!(read(&fits, 65_536, |_| true).len(), 1);
    }

    #[test]
    fn a_stop_ends_the_reading() {
        let stop = AtomicBool::new(false);
        let mut n = 0;
        let whole = each_line(
            BufReader::with_capacity(2, &b"a\nb\nc\n"[..]),
            &stop,
            |_| true,
            |_| {
                n += 1;
                stop.store(true, Ordering::Relaxed);
            },
        );
        assert!(!whole.unwrap());
        assert_eq!(n, 1);
    }
}
