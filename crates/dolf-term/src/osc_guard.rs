//! Bounds OSC payloads before they reach `vte` (whose std build keeps an unbounded OSC buffer).
//!
//! The guard sits in front of the parser. Plain bytes pass straight through; an OSC sequence is
//! buffered until it terminates and is forwarded whole, or dropped entirely if it outgrows
//! [`MAX_OSC_BYTES`], so the parser never sees an unterminated, unbounded string.
//!
//! The progress of a program and what a shell says of itself (see [`report`]) are consumed here:
//! the engine has no use for them, so the parser gets a no-op `ESC \` instead.

mod progress;
mod report;
mod shell;

pub use progress::{Progress, ProgressReport};
use report::Report;
pub use shell::ShellReport;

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
    /// The reports of the shell since the last [`OscGuard::take_shell`], coalesced.
    shell: Option<ShellReport>,
    /// A report ended by `ESC`: it counts only if the next byte completes the ST.
    held: Option<Report>,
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
            shell: None,
            held: None,
        }
    }

    /// Takes the valid OSC 9;4 reports seen since the previous call, coalesced.
    pub(crate) fn take_progress(&mut self) -> Option<ProgressReport> {
        self.progress.take()
    }

    /// Takes what the shell reported since the previous call, coalesced.
    pub(crate) fn take_shell(&mut self) -> Option<ShellReport> {
        self.shell.take()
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
                        if report::is_report(self.payload()) {
                            self.end_report(term, sink);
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

    fn payload(&self) -> &[u8] {
        self.buf.get(self.base()..).unwrap_or_default()
    }

    fn accept(&mut self, report: Option<Report>) {
        match report {
            Some(Report::Progress(p)) => ProgressReport::merge_into(&mut self.progress, p.into()),
            Some(Report::Shell(s)) => ShellReport::merge_into(&mut self.shell, s),
            None => {}
        }
    }

    /// Consumes a terminated report. The parser gets a no-op ST in its place, so whatever the
    /// OSC interrupted is closed exactly as the OSC would have closed it. Only BEL or `ESC \`
    /// make it count; CAN and SUB abort it.
    fn end_report(&mut self, term: u8, sink: &mut impl FnMut(&[u8])) {
        let parsed = report::parse(self.payload());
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
                self.accept(parsed);
                self.state = State::Ground;
            }
            _ => self.state = State::Ground,
        }
    }

    /// Advance through the dropped part of an oversized OSC (or the ST after a report);
    /// returns the bytes consumed.
    fn discard_step(&mut self, rest: &[u8]) -> usize {
        if self.state == State::DiscardEsc {
            let held = self.held.take();
            if rest[0] == BACKSLASH {
                self.accept(held);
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

    /// Size limit of the OSC being buffered: titles and reports get a much smaller one.
    fn limit(&self) -> usize {
        let base = self.base();
        if let Some(max) = report::limit(self.payload()) {
            return base + max;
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
mod tests;
