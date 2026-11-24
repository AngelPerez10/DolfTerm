//! Bounds OSC payloads before they reach `vte` (whose std build keeps an unbounded OSC buffer).
//!
//! The guard sits in front of the parser. Plain bytes pass straight through; an OSC sequence is
//! buffered until it terminates and is forwarded whole, or dropped entirely if it outgrows
//! [`MAX_OSC_BYTES`], so the parser never sees an unterminated, unbounded string.

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const BACKSLASH: u8 = 0x5c;

/// Maximum size of one buffered OSC sequence, `ESC ]` included.
pub const MAX_OSC_BYTES: usize = 65_536;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Outside any escape sequence.
    Ground,
    /// An `ESC` was seen and is held back until the next byte decides what it begins.
    Esc,
    /// Accumulating an OSC (`buf` starts with `ESC ]`).
    Osc,
    /// Dropping the rest of an oversized OSC.
    Discard,
    /// `ESC` seen while discarding: `\` ends the discard, anything else is a fresh `Esc`.
    DiscardEsc,
}

pub(crate) struct OscGuard {
    state: State,
    buf: Vec<u8>,
    /// The parser was left inside an OSC that was ended by an `ESC` we still hold or consumed
    /// into a new buffer; it must be closed if that buffer ends up discarded.
    parser_in_osc: bool,
}

fn is_terminator(b: u8) -> bool {
    matches!(b, BEL | CAN | SUB | ESC)
}

impl OscGuard {
    pub(crate) fn new() -> OscGuard {
        OscGuard {
            state: State::Ground,
            buf: Vec::new(),
            parser_in_osc: false,
        }
    }

    /// Bytes currently held in the OSC buffer (tests only).
    #[cfg(test)]
    pub(crate) fn buffered_len(&self) -> usize {
        self.buf.len()
    }

    /// Run `input` through the guard, calling `sink` with the bytes that may reach the parser.
    pub(crate) fn filter(&mut self, input: &[u8], sink: &mut impl FnMut(&[u8])) {
        let mut i = 0;
        while i < input.len() {
            let rest = &input[i..];
            match self.state {
                State::Ground => {
                    if let Some(p) = rest.iter().position(|&b| b == ESC) {
                        if p > 0 {
                            sink(&rest[..p]);
                        }
                        self.state = State::Esc;
                        i += p + 1;
                    } else {
                        sink(rest);
                        i = input.len();
                    }
                }
                State::Esc => match rest[0] {
                    b']' => {
                        self.buf.clear();
                        self.buf.extend_from_slice(&[ESC, b']']);
                        self.state = State::Osc;
                        i += 1;
                    }
                    ESC => {
                        // The held ESC is a lone one; the new ESC is held in turn.
                        sink(&[ESC]);
                        self.parser_in_osc = false;
                        i += 1;
                    }
                    _ => {
                        sink(&[ESC]);
                        self.parser_in_osc = false;
                        self.state = State::Ground;
                    }
                },
                State::Osc => {
                    let n = rest
                        .iter()
                        .position(|&b| is_terminator(b))
                        .unwrap_or(rest.len());
                    if self.buf.len() + n > MAX_OSC_BYTES {
                        self.start_discard(sink);
                        i += n;
                        continue;
                    }
                    self.buf.extend_from_slice(&rest[..n]);
                    i += n;
                    if let Some(&term) = input.get(i) {
                        i += 1;
                        sink(&self.buf);
                        self.buf.clear();
                        if term == ESC {
                            // Ends the OSC like in the parser, but the ESC is held, not forwarded.
                            self.parser_in_osc = true;
                            self.state = State::Esc;
                        } else {
                            sink(&[term]);
                            self.parser_in_osc = false;
                            self.state = State::Ground;
                        }
                    }
                }
                State::Discard => {
                    let n = rest
                        .iter()
                        .position(|&b| is_terminator(b))
                        .unwrap_or(rest.len());
                    i += n;
                    if let Some(&term) = input.get(i) {
                        i += 1;
                        self.state = if term == ESC {
                            State::DiscardEsc
                        } else {
                            State::Ground
                        };
                    }
                }
                State::DiscardEsc => {
                    if rest[0] == BACKSLASH {
                        i += 1;
                        self.state = State::Ground;
                    } else {
                        self.state = State::Esc;
                    }
                }
            }
        }
    }

    /// Drop the buffered OSC and everything up to its terminator.
    fn start_discard(&mut self, sink: &mut impl FnMut(&[u8])) {
        self.buf.clear();
        self.buf.shrink_to(MAX_OSC_BYTES);
        if self.parser_in_osc {
            // Close the previously forwarded, unterminated OSC (`ESC` + ST) so the parser does not
            // keep accumulating the text that follows the dropped one.
            sink(&[ESC, BACKSLASH]);
            self.parser_in_osc = false;
        }
        self.state = State::Discard;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(g: &mut OscGuard, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        g.filter(input, &mut |s| out.extend_from_slice(s));
        out
    }

    #[test]
    fn plain_text_passes_through_unchanged() {
        assert_eq!(
            run(&mut OscGuard::new(), b"hello\r\n\x1b[31mred"),
            b"hello\r\n\x1b[31mred"
        );
    }
    #[test]
    fn split_escape_sequences_pass_through() {
        let mut g = OscGuard::new();
        let mut out = run(&mut g, b"a\x1b");
        out.extend(run(&mut g, b"[31mb"));
        assert_eq!(out, b"a\x1b[31mb");
    }
    #[test]
    fn osc_split_across_calls_is_forwarded_whole() {
        let mut g = OscGuard::new();
        let mut out = run(&mut g, b"\x1b]0;ti");
        out.extend(run(&mut g, b"tle\x1b"));
        out.extend(run(&mut g, b"\\x"));
        assert_eq!(out, b"\x1b]0;title\x1b\\x");
    }
    #[test]
    fn oversized_osc_is_dropped_entirely_and_memory_bounded() {
        let mut g = OscGuard::new();
        let mut out = run(&mut g, b"\x1b]0;");
        for _ in 0..256 {
            out.extend(run(&mut g, &vec![b'A'; 65_536]));
            assert!(g.buffered_len() <= MAX_OSC_BYTES);
        }
        out.extend(run(&mut g, b"\x07ok"));
        assert_eq!(out, b"ok");
    }
    #[test]
    fn bel_can_and_sub_terminate_and_are_forwarded_after_the_buffer() {
        for t in [0x07u8, 0x18, 0x1a] {
            let mut g = OscGuard::new();
            let input = [b"\x1b]0;t".as_slice(), &[t], b"z"].concat();
            assert_eq!(run(&mut g, &input), input);
            assert_eq!(g.buffered_len(), 0);
        }
    }
    #[test]
    fn esc_terminating_an_osc_is_forwarded_exactly_once() {
        let mut g = OscGuard::new();
        assert_eq!(run(&mut g, b"\x1b]0;t\x1b"), b"\x1b]0;t");
        assert_eq!(run(&mut g, b"[1m"), b"\x1b[1m");
    }
    #[test]
    fn esc_terminating_an_osc_may_begin_the_next_osc() {
        let mut g = OscGuard::new();
        let out = run(&mut g, b"\x1b]0;a\x1b]2;b\x07x");
        assert_eq!(out, b"\x1b]0;a\x1b]2;b\x07x");
    }
    #[test]
    fn esc_esc_bracket_still_starts_a_guarded_osc() {
        let mut g = OscGuard::new();
        let mut out = run(&mut g, b"\x1b\x1b]0;");
        for _ in 0..4 {
            out.extend(run(&mut g, &vec![b'A'; 65_536]));
        }
        out.extend(run(&mut g, b"\x07ok"));
        assert_eq!(out, b"\x1bok");
    }
    #[test]
    fn discarding_after_an_unterminated_forwarded_osc_closes_it_for_the_parser() {
        // `ESC ]0;a ESC` leaves the parser inside an OSC; the next, oversized OSC is dropped, so the
        // guard must close the first one or the parser would swallow everything that follows.
        let mut g = OscGuard::new();
        let mut out = run(&mut g, b"\x1b]0;a\x1b]0;");
        out.extend(run(&mut g, &vec![b'A'; 70_000]));
        out.extend(run(&mut g, b"\x07ok"));
        assert_eq!(out, b"\x1b]0;a\x1b\\ok");
    }
    #[test]
    fn discard_ends_on_esc_backslash_and_forwards_other_escapes() {
        let mut g = OscGuard::new();
        let mut big = b"\x1b]0;".to_vec();
        big.extend(std::iter::repeat_n(b'A', 70_000));
        let mut a = big.clone();
        a.extend(b"\x1b\\ok");
        assert_eq!(run(&mut g, &a), b"ok");
        let mut b = big;
        b.extend(b"\x1b[1mok");
        assert_eq!(run(&mut g, &b), b"\x1b[1mok");
    }
    #[test]
    fn discard_esc_followed_by_osc_starts_a_new_guarded_osc() {
        let mut g = OscGuard::new();
        let mut a = b"\x1b]0;".to_vec();
        a.extend(std::iter::repeat_n(b'A', 70_000));
        a.extend(b"\x1b]2;t\x07");
        assert_eq!(run(&mut g, &a), b"\x1b]2;t\x07");
    }
    #[test]
    fn oversized_osc_releases_excess_capacity() {
        let mut g = OscGuard::new();
        let mut a = b"\x1b]0;".to_vec();
        a.extend(std::iter::repeat_n(b'A', MAX_OSC_BYTES - 6));
        run(&mut g, &a);
        run(&mut g, &vec![b'A'; 2_000]);
        assert!(g.buf.capacity() <= MAX_OSC_BYTES);
    }
    #[test]
    fn ground_text_is_forwarded_as_subslices_of_the_input() {
        let input = b"abc\x1b[1mdef";
        let range = input.as_ptr_range();
        let mut g = OscGuard::new();
        g.filter(input, &mut |s| {
            if s != b"\x1b" {
                assert!(range.contains(&s.as_ptr()), "copied slice {s:?}");
            }
        });
    }
    #[test]
    fn byte_at_a_time_equals_whole_input() {
        let input = b"a\x1b]0;t\x1b\\b\x1b]2;u\x07\x1b\x1b[c\x1b]x\x18z";
        let mut whole = OscGuard::new();
        let expected = run(&mut whole, input);
        let mut g = OscGuard::new();
        let mut out = Vec::new();
        for b in input {
            out.extend(run(&mut g, &[*b]));
        }
        assert_eq!(out, expected);
    }
}
