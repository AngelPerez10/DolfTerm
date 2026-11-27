//! Bounds OSC payloads before they reach `vte` (whose std build keeps an unbounded OSC buffer).
//!
//! The guard sits in front of the parser. Plain bytes pass straight through; an OSC sequence is
//! buffered until it terminates and is forwarded whole, or dropped entirely if it outgrows
//! [`MAX_OSC_BYTES`], so the parser never sees an unterminated, unbounded string.
//!
//! OSC 9;4 (`ConEmu` / Windows Terminal progress) is consumed here: the engine has no use for
//! it, so the guard parses it into a [`Progress`] and hands the parser a no-op `ESC \` instead.

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const BACKSLASH: u8 = 0x5c;

/// Maximum size of one buffered OSC sequence, `ESC ]` included.
pub const MAX_OSC_BYTES: usize = 65_536;

/// Largest OSC 9;4 payload after the `9;4;` head; longer ones are dropped without an event.
const MAX_PROGRESS_OSC_PAYLOAD: usize = 32;

/// Taskbar-style progress reported with `ESC ] 9 ; 4 ; state [; percent] ST`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// State 0: no progress.
    Clear,
    /// State 1, with its percentage (0-100).
    Normal(u8),
    /// State 2, with its percentage (0-100).
    Error(u8),
    /// State 3: busy without a known percentage.
    Indeterminate,
    /// State 4, with its percentage (0-100).
    Warning(u8),
}

impl Progress {
    /// The OSC 9;4 state number (0-4).
    #[must_use]
    pub fn state(self) -> u8 {
        match self {
            Progress::Clear => 0,
            Progress::Normal(_) => 1,
            Progress::Error(_) => 2,
            Progress::Indeterminate => 3,
            Progress::Warning(_) => 4,
        }
    }

    /// Whether the state reports work going on (states 1, 3 and 4).
    #[must_use]
    pub fn is_working(self) -> bool {
        matches!(
            self,
            Progress::Normal(_) | Progress::Indeterminate | Progress::Warning(_)
        )
    }
}

/// Several OSC 9;4 reports coalesced into one: the latest, and whether any of them reported
/// work. A run that starts and ends before the host looks (`9;4;3` then `9;4;0` in one read)
/// still shows that it worked, so the host can see it end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgressReport {
    /// The latest report.
    pub last: Progress,
    /// Some report since the previous take was a working state (1, 3 or 4).
    pub worked: bool,
}

impl ProgressReport {
    /// This report followed by the `later` one.
    #[must_use]
    pub fn then(self, later: ProgressReport) -> ProgressReport {
        ProgressReport {
            last: later.last,
            worked: self.worked || later.worked,
        }
    }

    /// Adds `later` to the coalesced report in `slot` (or fills it).
    pub fn merge_into(slot: &mut Option<ProgressReport>, later: ProgressReport) {
        *slot = Some(match *slot {
            Some(earlier) => earlier.then(later),
            None => later,
        });
    }
}

impl From<Progress> for ProgressReport {
    fn from(last: Progress) -> ProgressReport {
        ProgressReport {
            last,
            worked: last.is_working(),
        }
    }
}

/// Decimal number made only of ASCII digits; `None` if empty, not numeric or too large.
fn number(field: &[u8]) -> Option<u32> {
    if field.is_empty() {
        return None;
    }
    field.iter().try_fold(0u32, |n, &b| {
        if b.is_ascii_digit() {
            n.checked_mul(10)?.checked_add(u32::from(b - b'0'))
        } else {
            None
        }
    })
}

/// Parses what follows `9;4` in an OSC payload: `;state` or `;state;percent` (a missing or
/// empty percent is 0).
fn parse_progress(rest: &[u8]) -> Option<Progress> {
    let fields = rest.strip_prefix(b";")?;
    let mut parts = fields.split(|&b| b == b';');
    let state = number(parts.next()?)?;
    let percent = match parts.next() {
        None | Some([]) => 0,
        Some(field) => number(field)?,
    };
    if parts.next().is_some() || percent > 100 {
        return None;
    }
    let percent = u8::try_from(percent).ok()?;
    Some(match state {
        0 => Progress::Clear,
        1 => Progress::Normal(percent),
        2 => Progress::Error(percent),
        3 => Progress::Indeterminate,
        4 => Progress::Warning(percent),
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Outside any escape sequence.
    Ground,
    /// An `ESC` was seen and is held back until the next byte decides what it begins.
    Esc,
    /// The parser is in its Escape state and the `ESC` was already delivered (nothing is held).
    /// Only reached through bytes that keep the parser in Escape (see `stays_in_escape`).
    EscSent,
    /// Accumulating an OSC (`buf` starts with `ESC ]`, or with `]` if the `ESC` was delivered).
    Osc,
    /// Dropping the rest of an oversized OSC.
    Discard,
    /// `ESC` seen while discarding: `\` ends the discard, anything else is a fresh `Esc`.
    DiscardEsc,
}

pub(crate) struct OscGuard {
    state: State,
    buf: Vec<u8>,
    /// Incomplete UTF-8 sequence (at most 3 bytes) held back at the end of the last call, so the
    /// parser is never handed a split valid sequence (its partial-sequence path drops bytes).
    pend: Vec<u8>,
    /// Valid OSC 9;4 reports since the last [`OscGuard::take_progress`], coalesced.
    progress: Option<ProgressReport>,
    /// An OSC 9;4 ended by `ESC`: it counts only if the next byte completes the ST.
    held: Option<Progress>,
}

/// Length of the UTF-8 sequence a lead byte starts (0 if it is not a lead byte).
fn utf8_len(lead: u8) -> usize {
    match lead {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 0,
    }
}

fn is_continuation(b: u8) -> bool {
    b & 0xc0 == 0x80
}

/// Number of trailing bytes of `bytes` that form an incomplete (but so far well-formed) UTF-8
/// sequence.
fn incomplete_utf8_tail(bytes: &[u8]) -> usize {
    for back in 1..=bytes.len().min(3) {
        let b = bytes[bytes.len() - back];
        if !is_continuation(b) {
            return if utf8_len(b) > back { back } else { 0 };
        }
    }
    0
}

/// C0 bytes the parser silently ignores inside an OSC string.
fn ignored_in_osc(b: u8) -> bool {
    matches!(b, 0x00..=0x06 | 0x08..=0x17 | 0x19 | 0x1c..=0x1f)
}

/// Payload size above which OSC 0/1/2 (titles) are dropped: the engine clones the raw title onto
/// its title stack (4096 deep), so a large title would be amplified.
const MAX_TITLE_OSC_PAYLOAD: usize = 2_048;

/// Bytes that leave the parser in its Escape state (executed or ignored there).
fn stays_in_escape(b: u8) -> bool {
    matches!(b, 0x00..=0x17 | 0x19 | 0x1c..=0x1f | 0x7f..=0xff)
}

fn is_terminator(b: u8) -> bool {
    matches!(b, BEL | CAN | SUB | ESC)
}

impl OscGuard {
    pub(crate) fn new() -> OscGuard {
        OscGuard {
            state: State::Ground,
            buf: Vec::new(),
            pend: Vec::new(),
            progress: None,
            held: None,
        }
    }

    /// Takes the valid OSC 9;4 reports seen since the previous call, coalesced.
    pub(crate) fn take_progress(&mut self) -> Option<ProgressReport> {
        self.progress.take()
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
                    if !self.pend.is_empty() {
                        i += self.complete_pending(rest, sink);
                    } else if let Some(p) = rest.iter().position(|&b| b == ESC) {
                        if p > 0 {
                            sink(&rest[..p]);
                        }
                        self.state = State::Esc;
                        i += p + 1;
                    } else {
                        let keep = incomplete_utf8_tail(rest);
                        if keep < rest.len() {
                            sink(&rest[..rest.len() - keep]);
                        }
                        self.pend.extend_from_slice(&rest[rest.len() - keep..]);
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
                        i += 1;
                    }
                    b if stays_in_escape(b) => {
                        sink(&[ESC, b]);
                        self.state = State::EscSent;
                        i += 1;
                    }
                    _ => {
                        sink(&[ESC]);
                        self.state = State::Ground;
                    }
                },
                State::EscSent => match rest[0] {
                    b']' => {
                        self.buf.clear();
                        self.buf.push(b']');
                        self.state = State::Osc;
                        i += 1;
                    }
                    ESC => {
                        self.state = State::Esc;
                        i += 1;
                    }
                    b if stays_in_escape(b) => {
                        sink(&[b]);
                        i += 1;
                    }
                    _ => self.state = State::Ground,
                },
                State::Osc => {
                    let n = rest
                        .iter()
                        .position(|&b| is_terminator(b))
                        .unwrap_or(rest.len());
                    // Ignored C0 bytes are not stored (so the size checks are exact), and nothing
                    // is copied past one byte over the hard limit.
                    let room = MAX_OSC_BYTES + 1 - self.buf.len();
                    self.buf.extend(
                        rest[..n]
                            .iter()
                            .copied()
                            .filter(|&b| !ignored_in_osc(b))
                            .take(room),
                    );
                    if self.buf.len() > self.limit() {
                        self.start_discard(sink);
                        i += n;
                        continue;
                    }
                    i += n;
                    if let Some(&term) = input.get(i) {
                        i += 1;
                        if self.is_progress() {
                            self.end_progress(term, sink);
                            continue;
                        }
                        sink(&self.buf);
                        self.buf.clear();
                        if term == ESC {
                            // Ends the OSC like in the parser, but the ESC is held, not forwarded.
                            self.state = State::Esc;
                        } else {
                            sink(&[term]);
                            self.state = State::Ground;
                        }
                    }
                }
                State::Discard | State::DiscardEsc => i += self.discard_step(rest),
            }
        }
    }

    /// Finish the held UTF-8 sequence with bytes from `rest`; returns the bytes consumed.
    fn complete_pending(&mut self, rest: &[u8], sink: &mut impl FnMut(&[u8])) -> usize {
        let need = utf8_len(self.pend[0]);
        let mut used = 0;
        while self.pend.len() < need && used < rest.len() && is_continuation(rest[used]) {
            self.pend.push(rest[used]);
            used += 1;
        }
        // Complete, or interrupted by a non-continuation byte (invalid: forwarded as it is).
        if self.pend.len() == need || used < rest.len() {
            sink(&self.pend);
            self.pend.clear();
        }
        used
    }

    /// Payload offset in `buf` (after `ESC ]`, or after `]` when the `ESC` was delivered).
    fn base(&self) -> usize {
        if self.buf.first() == Some(&ESC) { 2 } else { 1 }
    }

    /// The bytes after the `9;4` head if the buffered OSC is an OSC 9;4.
    fn progress_rest(&self) -> Option<&[u8]> {
        let rest = self.buf.get(self.base()..)?.strip_prefix(b"9;4")?;
        (rest.is_empty() || rest[0] == b';').then_some(rest)
    }

    fn is_progress(&self) -> bool {
        self.progress_rest().is_some()
    }

    /// Consumes a terminated OSC 9;4. The parser gets a no-op ST in its place, so whatever the
    /// OSC interrupted is closed exactly as the OSC would have closed it. Only BEL or `ESC \`
    /// make it count; CAN and SUB abort it.
    fn end_progress(&mut self, term: u8, sink: &mut impl FnMut(&[u8])) {
        let parsed = self.progress_rest().and_then(parse_progress);
        // With only `]` buffered the parser already holds the ESC: the backslash alone is the ST.
        if self.base() == 2 {
            sink(&[ESC, BACKSLASH]);
        } else {
            sink(&[BACKSLASH]);
        }
        self.buf.clear();
        match term {
            ESC => {
                self.held = parsed;
                self.state = State::DiscardEsc;
            }
            BEL => {
                if let Some(p) = parsed {
                    ProgressReport::merge_into(&mut self.progress, p.into());
                }
                self.state = State::Ground;
            }
            _ => self.state = State::Ground,
        }
    }

    /// Advance through the dropped part of an oversized OSC (or the ST after an OSC 9;4);
    /// returns the bytes consumed.
    fn discard_step(&mut self, rest: &[u8]) -> usize {
        if self.state == State::DiscardEsc {
            let held = self.held.take();
            if rest[0] == BACKSLASH {
                if let Some(p) = held {
                    ProgressReport::merge_into(&mut self.progress, p.into());
                }
                self.state = State::Ground;
                return 1;
            }
            // Not an ST: the ESC begins something new and `rest[0]` is reprocessed after it.
            self.state = State::Esc;
            return 0;
        }
        let n = rest
            .iter()
            .position(|&b| is_terminator(b))
            .unwrap_or(rest.len());
        match rest.get(n) {
            Some(&ESC) => {
                self.state = State::DiscardEsc;
                n + 1
            }
            Some(_) => {
                self.state = State::Ground;
                n + 1
            }
            None => n,
        }
    }

    /// Size limit of the OSC being buffered: titles get a much smaller one.
    fn limit(&self) -> usize {
        let base = self.base();
        if self.buf.get(base..base + 4) == Some(&b"9;4;"[..]) {
            return base + 4 + MAX_PROGRESS_OSC_PAYLOAD;
        }
        match self.buf.get(base..base + 2) {
            Some([b'0' | b'1' | b'2', b';']) => base + 2 + MAX_TITLE_OSC_PAYLOAD,
            _ => MAX_OSC_BYTES,
        }
    }

    /// Drop the buffered OSC and everything up to its terminator.
    fn start_discard(&mut self, sink: &mut impl FnMut(&[u8])) {
        self.held = None;
        self.buf.clear();
        self.buf.shrink_to(MAX_OSC_BYTES);
        // ESC takes every parser state (open OSC, DCS, APC, half a CSI) to Escape and a backslash
        // is a no-op ST there: whatever the dropped OSC interrupted can no longer swallow or
        // combine with what follows.
        sink(&[ESC, BACKSLASH]);
        self.state = State::Discard;
    }
}

#[cfg(test)]
mod props;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_that_keep_the_parser_in_escape_do_not_hide_an_osc() {
        // vte stays in Escape for these, so `ESC <byte> ]` still opens an OSC there.
        for b in [0x00u8, 0x0d, 0x17, 0x19, 0x1c, 0x1f, 0x7f, 0x80, 0xc3, 0xff] {
            for prefix in [&b"\x1b"[..], b"\x1b]0;a\x1b", b"\x1b\x1b"] {
                let mut g = OscGuard::new();
                let mut input = prefix.to_vec();
                input.extend([b, b']']);
                input.extend(b"0;");
                input.extend(std::iter::repeat_n(b'x', 200_000));
                input.extend(b"\x07after");
                let out = run(&mut g, &input);
                assert!(
                    out.len() < 100,
                    "byte {b:#x} prefix {prefix:?}: {} bytes",
                    out.len()
                );
                assert!(out.ends_with(b"after"));
            }
        }
    }
    #[test]
    fn escape_state_bytes_are_forwarded_in_order() {
        let input = b"\x1b\x00\x0d\x7f\xc3]0;t\x07z";
        let mut g = OscGuard::new();
        assert_eq!(run(&mut g, input), input);
    }
    #[test]
    fn can_and_sub_leave_escape_so_a_following_bracket_is_plain_text() {
        let input = b"\x1b\x00\x18]0;t\x07";
        let mut g = OscGuard::new();
        assert_eq!(run(&mut g, input), input);
        assert_eq!(g.buffered_len(), 0);
    }
    #[test]
    fn discard_always_closes_whatever_the_parser_was_in() {
        for prefix in [&b"\x1bPq"[..], b"\x1b_apc", b"hi\x1b[2", b"\x1b\x1b"] {
            let mut g = OscGuard::new();
            let mut input = prefix.to_vec();
            input.extend(b"\x1b]0;");
            input.extend(std::iter::repeat_n(b'x', 70_000));
            input.extend(b"\x07after");
            let out = run(&mut g, &input);
            assert!(out.ends_with(b"\x1b\\after"), "{prefix:?}");
        }
    }
    #[test]
    fn padded_title_heads_are_limited_and_ignored_c0_bytes_are_not_forwarded() {
        let padded: [(&[u8], &[u8]); 4] = [
            (b"2\x01;", b"2;"),
            (b"\x012;", b"2;"),
            (b"0\x1f;", b"0;"),
            (b"\x00\x002\x00;", b"2;"),
        ];
        for (head, clean) in padded {
            let mut g = OscGuard::new();
            let mut input = b"\x1b]".to_vec();
            input.extend(head);
            input.extend(std::iter::repeat_n(b'x', MAX_TITLE_OSC_PAYLOAD + 1));
            input.extend(b"\x07");
            assert_eq!(run(&mut g, &input), b"\x1b\\");
            let mut input = b"\x1b]".to_vec();
            input.extend(head);
            input.extend(b"h\x02i\x07");
            let expected = [b"\x1b]", clean, b"hi\x07"].concat();
            assert_eq!(run(&mut g, &input), expected);
        }
    }
    #[test]
    fn long_title_osc_is_dropped_but_other_oscs_may_be_long() {
        for head in [&b"0;"[..], b"1;", b"2;"] {
            let mut g = OscGuard::new();
            let mut input = b"\x1b]".to_vec();
            input.extend(head);
            input.extend(std::iter::repeat_n(b'x', MAX_TITLE_OSC_PAYLOAD + 1));
            input.extend(b"\x07");
            assert_eq!(run(&mut g, &input), b"\x1b\\");
            let mut input = b"\x1b]".to_vec();
            input.extend(head);
            input.extend(std::iter::repeat_n(b'x', MAX_TITLE_OSC_PAYLOAD));
            input.extend(b"\x07");
            assert_eq!(run(&mut g, &input), input);
        }
        let mut g = OscGuard::new();
        let mut input = b"\x1b]52;c;".to_vec();
        input.extend(std::iter::repeat_n(b'x', 10_000));
        input.extend(b"\x07");
        assert_eq!(run(&mut g, &input), input);
    }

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
        // The dropped OSC is replaced by a no-op ST.
        assert_eq!(out, b"\x1b\\ok");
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
        // The lone ESC is forwarded, the dropped OSC becomes `ESC \`.
        assert_eq!(out, b"\x1b\x1b\\ok");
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
        assert_eq!(run(&mut g, &a), b"\x1b\\ok");
        let mut b = big;
        b.extend(b"\x1b[1mok");
        assert_eq!(run(&mut g, &b), b"\x1b\\\x1b[1mok");
    }
    #[test]
    fn discard_esc_followed_by_osc_starts_a_new_guarded_osc() {
        let mut g = OscGuard::new();
        let mut a = b"\x1b]0;".to_vec();
        a.extend(std::iter::repeat_n(b'A', 70_000));
        a.extend(b"\x1b]2;t\x07");
        assert_eq!(run(&mut g, &a), b"\x1b\\\x1b]2;t\x07");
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
