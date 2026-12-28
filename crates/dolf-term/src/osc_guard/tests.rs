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
