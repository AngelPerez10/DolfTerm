//! Differential property tests: the guard against a raw `vte` parser fed the unguarded stream.
use super::report::is_report;
use super::{MAX_OSC_BYTES, OscGuard, ignored_in_osc, is_terminator};
use alacritty_terminal::vte::{Params, Parser, Perform};
use proptest::prelude::*;

/// Records everything the parser dispatches, as comparable strings.
#[derive(Default)]
struct Rec(Vec<String>);

fn flat(p: &Params) -> Vec<Vec<u16>> {
    p.iter().map(<[u16]>::to_vec).collect()
}

impl Perform for Rec {
    fn print(&mut self, c: char) {
        self.0.push(format!("print {c:?}"));
    }
    fn execute(&mut self, b: u8) {
        self.0.push(format!("exec {b}"));
    }
    fn hook(&mut self, p: &Params, i: &[u8], ig: bool, a: char) {
        self.0.push(format!("hook {:?} {i:?} {ig} {a}", flat(p)));
    }
    fn put(&mut self, b: u8) {
        self.0.push(format!("put {b}"));
    }
    fn unhook(&mut self) {
        self.0.push("unhook".into());
    }
    fn osc_dispatch(&mut self, p: &[&[u8]], bell: bool) {
        self.0.push(format!("osc {p:?} {bell}"));
    }
    fn csi_dispatch(&mut self, p: &Params, i: &[u8], ig: bool, a: char) {
        self.0.push(format!("csi {:?} {i:?} {ig} {a}", flat(p)));
    }
    fn esc_dispatch(&mut self, i: &[u8], ig: bool, b: u8) {
        self.0.push(format!("esc {i:?} {ig} {b}"));
    }
}

fn raw(input: &[u8]) -> Vec<String> {
    let mut rec = Rec::default();
    Parser::new().advance(&mut rec, input);
    rec.0
}

fn guarded(input: &[u8], chunk: usize) -> Vec<String> {
    let mut rec = Rec::default();
    let mut parser = Parser::new();
    let mut guard = OscGuard::new();
    for c in input.chunks(chunk.max(1)) {
        guard.filter(c, &mut |s| parser.advance(&mut rec, s));
    }
    rec.0
}

/// Settles anything the guard still holds (an open OSC, a held ESC) so both sides can be compared.
const FLUSH: &[u8] = &[0x18, 0x18];

fn byte() -> impl Strategy<Value = u8> {
    prop_oneof![
        proptest::sample::select(vec![
            0x1b, b']', 0x07, 0x18, 0x1a, b'\\', b'P', b'_', b'[', b'0', b'1', b'2', b';', b'c',
            b'6', b'n', b'x', 0x00, 0x0d, 0x7f, 0x80, 0xc3, 0xff, b' ', b'X', b'^',
        ]),
        any::<u8>(),
    ]
}

/// Whether `input` may hold one of the OSCs that the guard consumes on purpose: what follows any
/// `]` up to a terminator or the end, without the C0 bytes ignored inside an OSC (a superset of
/// the real ones).
fn may_hold_report(input: &[u8]) -> bool {
    let kept: Vec<u8> = input
        .iter()
        .copied()
        .filter(|&b| !ignored_in_osc(b))
        .collect();
    let after = |at: usize| {
        let rest = &kept[at + 1..];
        let end = rest.iter().position(|&b| is_terminator(b));
        &rest[..end.unwrap_or(rest.len())]
    };
    (0..kept.len()).any(|at| kept[at] == b']' && is_report(after(at)))
}

/// Fewer than `max` bytes without any of those OSCs.
fn bytes(max: usize) -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(byte(), 0..max)
        .prop_filter("the OSCs for the app are consumed by design", |bytes| {
            !may_hold_report(bytes)
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    /// With only small OSCs, none of them for the app, the guard is invisible to the parser,
    /// whatever the chunking.
    #[test]
    fn guard_is_transparent_for_small_oscs(
        input in bytes(120),
        chunk in 1usize..8,
    ) {
        let input = [input.as_slice(), FLUSH].concat();
        prop_assert_eq!(guarded(&input, chunk), raw(&input));
    }

    /// One oversized OSC behaves as if it were replaced by `ESC \`.
    #[test]
    fn oversized_osc_is_equivalent_to_an_st(
        prefix in bytes(40),
        suffix in bytes(40),
        which in 0usize..8,
        term in 0usize..4,
        chunk in prop_oneof![Just(1usize), Just(7), Just(4_096), Just(1_000_000)],
    ) {
        let (head, len): (&[u8], usize) = [
            (b"0;".as_slice(), 2_100),
            (b"2;".as_slice(), 3_000),
            (b"1;".as_slice(), 9_000),
            (b"".as_slice(), MAX_OSC_BYTES + 10),
            (b"52;".as_slice(), MAX_OSC_BYTES + 10),
            (b"2\x01;".as_slice(), 3_000),
            (b"\x010;".as_slice(), 2_100),
            (b"\x00\x001\x1f;".as_slice(), 5_000),
        ][which];
        // The terminator: BEL, CAN, SUB or ESC \ (the span replaced includes it).
        let terminator: &[u8] = [b"\x07".as_slice(), b"\x18", b"\x1a", b"\x1b\\"][term];
        let mut hostile = prefix.clone();
        hostile.extend_from_slice(b"\x1b]");
        hostile.extend_from_slice(head);
        hostile.extend(std::iter::repeat_n(b'x', len));
        hostile.extend_from_slice(terminator);
        hostile.extend_from_slice(&suffix);
        let mut expected_input = prefix;
        expected_input.extend_from_slice(b"\x1b\\");
        // CAN/SUB are executed by the parser as well; the guard swallows them with the OSC.
        expected_input.extend_from_slice(&suffix);
        hostile.extend_from_slice(FLUSH);
        expected_input.extend_from_slice(FLUSH);
        prop_assert_eq!(guarded(&hostile, chunk), raw(&expected_input));
    }

    /// An OSC for the app (the progress of a program, or what a shell says), valid or not, never
    /// reaches the parser: it behaves as if replaced by `ESC \`. (Which ones are reported is
    /// checked by the unit tests and `tests/progress.rs`.)
    #[test]
    fn a_report_is_equivalent_to_an_st(
        head in proptest::sample::select(vec!["9;4", "9;9", "7", "133"]),
        prefix in bytes(40),
        suffix in bytes(40),
        tail in proptest::collection::vec(
            proptest::sample::select(vec![b'0', b'1', b'3', b'5', b'9', b';', b'x']),
            0..8,
        ),
        term in 0usize..4,
        chunk in 1usize..8,
    ) {
        let terminator: &[u8] = [b"\x07".as_slice(), b"\x18", b"\x1a", b"\x1b\\"][term];
        let mut hostile = prefix.clone();
        hostile.extend_from_slice(b"\x1b]");
        hostile.extend_from_slice(head.as_bytes());
        // Alone or followed by `;` and the fields (`9;40` would be another OSC).
        if !tail.is_empty() {
            hostile.push(b';');
        }
        hostile.extend_from_slice(&tail);
        hostile.extend_from_slice(terminator);
        hostile.extend_from_slice(&suffix);
        hostile.extend_from_slice(FLUSH);
        let mut expected_input = prefix;
        expected_input.extend_from_slice(b"\x1b\\");
        expected_input.extend_from_slice(&suffix);
        expected_input.extend_from_slice(FLUSH);
        prop_assert_eq!(guarded(&hostile, chunk), raw(&expected_input));
    }
}
