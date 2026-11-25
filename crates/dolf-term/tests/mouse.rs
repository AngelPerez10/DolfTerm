use dolf_term::{
    GridSize, Modifiers, MouseButton, MouseEncoding, MouseEventKind, MouseModes, MouseReport,
    MouseTracking, Terminal, TerminalConfig, encode_focus, encode_mouse,
};

fn term(text: &str) -> Terminal {
    let mut t = Terminal::new(GridSize::new(80, 24), &TerminalConfig::default());
    t.advance(text.as_bytes());
    t
}

fn modes(tracking: MouseTracking, encoding: MouseEncoding) -> MouseModes {
    MouseModes {
        tracking,
        encoding,
        ..MouseModes::default()
    }
}

fn rep(button: MouseButton, kind: MouseEventKind, col: u16, row: u16) -> MouseReport {
    MouseReport {
        button,
        kind,
        col,
        row,
        mods: Modifiers::default(),
    }
}

const SGR: fn(MouseTracking) -> MouseModes = |t| modes(t, MouseEncoding::Sgr);

#[test]
fn modes_follow_decset() {
    let mut t = term("\x1b[?1002h\x1b[?1006h\x1b[?1004h");
    let m = t.mouse_modes();
    assert_eq!(m.tracking, MouseTracking::Drag);
    assert_eq!(m.encoding, MouseEncoding::Sgr);
    assert!(m.focus_events);
    t.advance(b"\x1b[?1002l");
    assert_eq!(t.mouse_modes().tracking, MouseTracking::Off);
}

#[test]
fn sgr_press_and_release() {
    let m = SGR(MouseTracking::Click);
    let press = rep(MouseButton::Left, MouseEventKind::Press, 0, 0);
    let release = rep(MouseButton::Left, MouseEventKind::Release, 0, 0);
    assert_eq!(encode_mouse(&press, m), Some(b"\x1b[<0;1;1M".to_vec()));
    assert_eq!(encode_mouse(&release, m), Some(b"\x1b[<0;1;1m".to_vec()));
}

#[test]
fn sgr_right_press_with_ctrl() {
    let mut r = rep(MouseButton::Right, MouseEventKind::Press, 9, 4);
    r.mods.ctrl = true;
    assert_eq!(
        encode_mouse(&r, SGR(MouseTracking::Click)),
        Some(b"\x1b[<18;10;5M".to_vec())
    );
}

#[test]
fn sgr_wheel_up() {
    let m = SGR(MouseTracking::Click);
    let up = rep(MouseButton::WheelUp, MouseEventKind::Press, 2, 3);
    assert_eq!(encode_mouse(&up, m), Some(b"\x1b[<64;3;4M".to_vec()));
    let rel = rep(MouseButton::WheelUp, MouseEventKind::Release, 2, 3);
    assert_eq!(encode_mouse(&rel, m), None);
}

#[test]
fn default_encoding_press_and_release() {
    let m = modes(MouseTracking::Click, MouseEncoding::Default);
    let press = rep(MouseButton::Left, MouseEventKind::Press, 0, 0);
    let release = rep(MouseButton::Left, MouseEventKind::Release, 0, 0);
    assert_eq!(
        encode_mouse(&press, m),
        Some(vec![0x1b, b'[', b'M', 32, 33, 33])
    );
    assert_eq!(
        encode_mouse(&release, m),
        Some(vec![0x1b, b'[', b'M', 35, 33, 33])
    );
}

#[test]
fn default_encoding_limit() {
    let m = modes(MouseTracking::Click, MouseEncoding::Default);
    let ok = rep(MouseButton::Left, MouseEventKind::Press, 222, 0);
    let bad = rep(MouseButton::Left, MouseEventKind::Press, 223, 0);
    assert_eq!(
        encode_mouse(&ok, m),
        Some(vec![0x1b, b'[', b'M', 32, 255, 33])
    );
    assert_eq!(encode_mouse(&bad, m), None);
}

#[test]
fn utf8_encoding_beyond_223() {
    let m = modes(MouseTracking::Click, MouseEncoding::Utf8);
    let r = rep(MouseButton::Left, MouseEventKind::Press, 300, 0);
    let mut expected = b"\x1b[M".to_vec();
    expected.push(32);
    expected.extend("\u{014D}".as_bytes());
    expected.push(33);
    assert_eq!(encode_mouse(&r, m), Some(expected));
    let far = rep(MouseButton::Left, MouseEventKind::Press, 2000, 0);
    assert_eq!(encode_mouse(&far, m), None);
}

#[test]
fn drag_reports_motion_only_with_a_button() {
    let m = SGR(MouseTracking::Drag);
    let with = rep(MouseButton::Left, MouseEventKind::Motion, 0, 0);
    let without = rep(MouseButton::None, MouseEventKind::Motion, 0, 0);
    assert_eq!(encode_mouse(&with, m), Some(b"\x1b[<32;1;1M".to_vec()));
    assert_eq!(encode_mouse(&without, m), None);
}

#[test]
fn motion_mode_reports_bare_motion() {
    let r = rep(MouseButton::None, MouseEventKind::Motion, 4, 1);
    assert_eq!(
        encode_mouse(&r, SGR(MouseTracking::Motion)),
        Some(b"\x1b[<35;5;2M".to_vec())
    );
}

#[test]
fn click_mode_ignores_motion() {
    let r = rep(MouseButton::Left, MouseEventKind::Motion, 0, 0);
    assert_eq!(encode_mouse(&r, SGR(MouseTracking::Click)), None);
}

#[test]
fn tracking_off_reports_nothing() {
    let m = SGR(MouseTracking::Off);
    for kind in [
        MouseEventKind::Press,
        MouseEventKind::Release,
        MouseEventKind::Motion,
    ] {
        assert_eq!(encode_mouse(&rep(MouseButton::Left, kind, 0, 0), m), None);
    }
    let wheel = rep(MouseButton::WheelUp, MouseEventKind::Press, 0, 0);
    assert_eq!(encode_mouse(&wheel, m), None);
}

#[test]
fn focus_reports_only_when_enabled() {
    let on = MouseModes {
        focus_events: true,
        ..MouseModes::default()
    };
    assert_eq!(encode_focus(true, on), Some(&b"\x1b[I"[..]));
    assert_eq!(encode_focus(false, on), Some(&b"\x1b[O"[..]));
    assert_eq!(encode_focus(true, MouseModes::default()), None);
}

#[test]
fn alt_screen_and_alternate_scroll_modes() {
    let mut t = term("");
    let initial = t.mouse_modes();
    assert!(!initial.alt_screen);
    assert!(
        initial.alternate_scroll,
        "engine enables alternate scroll by default"
    );
    t.advance(b"\x1b[?1049h");
    assert!(t.mouse_modes().alt_screen);
    t.advance(b"\x1b[?1007l");
    assert!(!t.mouse_modes().alternate_scroll);
    t.advance(b"\x1b[?1007h");
    assert!(t.mouse_modes().alternate_scroll);
}
