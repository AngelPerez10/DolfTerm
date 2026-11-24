use dolf_term::{
    GridSize, InputModes, Key, KeyEvent, Modifiers, Terminal, TerminalConfig, encode_key,
};

fn k(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Modifiers::default(),
        vk: 0,
        scan: 0,
    }
}
fn with(key: Key, shift: bool, alt: bool, ctrl: bool) -> KeyEvent {
    KeyEvent {
        key,
        mods: Modifiers { shift, ctrl, alt },
        vk: 0,
        scan: 0,
    }
}
fn enc(ev: KeyEvent) -> Vec<u8> {
    let Some(bytes) = encode_key(&ev, InputModes::default()) else {
        panic!("no encoding for {ev:?}");
    };
    bytes
}
#[test]
fn printable_and_unicode() {
    assert_eq!(enc(k(Key::Char('a'))), b"a");
    assert_eq!(enc(k(Key::Char('ñ'))), "ñ".as_bytes());
}
#[test]
fn ctrl_letters_and_symbols() {
    assert_eq!(enc(with(Key::Char('c'), false, false, true)), [0x03]);
    assert_eq!(enc(with(Key::Char('C'), true, false, true)), [0x03]);
    assert_eq!(enc(with(Key::Char(' '), false, false, true)), [0x00]);
    assert_eq!(enc(with(Key::Char('['), false, false, true)), [0x1b]);
    assert_eq!(enc(with(Key::Char('_'), false, false, true)), [0x1f]);
}
#[test]
fn alt_prefixes_escape() {
    assert_eq!(enc(with(Key::Char('x'), false, true, false)), b"\x1bx");
    assert_eq!(enc(with(Key::Char('c'), false, true, true)), b"\x1b\x03");
}
#[test]
fn enter_tab_backspace_escape() {
    assert_eq!(enc(k(Key::Enter)), b"\r");
    assert_eq!(
        encode_key(
            &k(Key::Enter),
            InputModes {
                newline_mode: true,
                ..Default::default()
            }
        )
        .unwrap(),
        b"\r\n"
    );
    assert_eq!(enc(with(Key::Tab, true, false, false)), b"\x1b[Z");
    assert_eq!(enc(k(Key::Backspace)), [0x7f]);
    assert_eq!(enc(with(Key::Backspace, false, false, true)), [0x08]);
    assert_eq!(enc(k(Key::Escape)), b"\x1b");
}
#[test]
fn arrows_normal_application_and_modified() {
    assert_eq!(enc(k(Key::Up)), b"\x1b[A");
    assert_eq!(
        encode_key(
            &k(Key::Up),
            InputModes {
                app_cursor: true,
                ..Default::default()
            }
        )
        .unwrap(),
        b"\x1bOA"
    );
    assert_eq!(enc(with(Key::Right, false, false, true)), b"\x1b[1;5C");
    assert_eq!(enc(with(Key::Left, true, true, true)), b"\x1b[1;8D");
    assert_eq!(enc(k(Key::Home)), b"\x1b[H");
    assert_eq!(enc(with(Key::End, true, false, false)), b"\x1b[1;2F");
}
#[test]
fn editing_keys() {
    assert_eq!(enc(k(Key::Delete)), b"\x1b[3~");
    assert_eq!(enc(with(Key::PageUp, false, false, true)), b"\x1b[5;5~");
}
#[test]
fn function_keys() {
    assert_eq!(enc(k(Key::F(1))), b"\x1bOP");
    assert_eq!(enc(with(Key::F(4), true, false, false)), b"\x1b[1;2S");
    assert_eq!(enc(k(Key::F(5))), b"\x1b[15~");
    assert_eq!(enc(k(Key::F(12))), b"\x1b[24~");
    assert_eq!(enc(with(Key::F(10), false, true, false)), b"\x1b[21;3~");
    assert_eq!(encode_key(&k(Key::F(13)), InputModes::default()), None);
}
#[test]
fn terminal_reports_application_cursor_mode() {
    let mut t = Terminal::new(GridSize::new(20, 5), &TerminalConfig::default());
    assert!(!t.input_modes().app_cursor);
    t.advance(b"\x1b[?1h");
    assert!(t.input_modes().app_cursor);
    t.advance(b"\x1b[?2004h");
    assert!(t.input_modes().bracketed_paste);
}

fn enc_modes(ev: KeyEvent, modes: InputModes) -> Vec<u8> {
    let Some(bytes) = encode_key(&ev, modes) else {
        panic!("no encoding for {ev:?}");
    };
    bytes
}
fn lnm() -> InputModes {
    InputModes {
        newline_mode: true,
        ..Default::default()
    }
}
fn app_cursor() -> InputModes {
    InputModes {
        app_cursor: true,
        ..Default::default()
    }
}

#[test]
fn controller_rulings_for_enter_and_backspace() {
    assert_eq!(enc(with(Key::Backspace, false, true, true)), b"\x1b\x08");
    assert_eq!(enc(with(Key::Enter, false, false, true)), b"\r");
    assert_eq!(enc(with(Key::Enter, true, false, false)), b"\r");
    assert_eq!(
        enc_modes(with(Key::Enter, true, false, false), lnm()),
        b"\r\n"
    );
    assert_eq!(
        enc_modes(with(Key::Enter, false, false, false), lnm()),
        b"\r\n"
    );
    assert_eq!(enc(with(Key::Enter, false, true, false)), b"\x1b\r");
    assert_eq!(enc(with(Key::Backspace, true, false, false)), [0x7f]);
    assert_eq!(enc(with(Key::Backspace, false, true, false)), b"\x1b\x7f");
}
#[test]
fn controller_rulings_for_tab_and_escape() {
    assert_eq!(enc(with(Key::Tab, false, false, true)), b"\t");
    assert_eq!(enc(with(Key::Tab, true, false, true)), b"\x1b[1;6Z");
    assert_eq!(enc(with(Key::Tab, false, true, false)), b"\x1b\t");
    assert_eq!(enc(with(Key::Escape, false, true, false)), b"\x1b\x1b");
}
#[test]
fn alt_and_ctrl_edge_cases_on_chars() {
    assert_eq!(
        enc(with(Key::Char('ñ'), false, true, false)),
        "\x1bñ".as_bytes()
    );
    assert_eq!(enc(with(Key::Char('?'), false, false, true)), b"?");
    assert_eq!(enc(with(Key::Char('/'), false, false, true)), [0x1f]);
}
#[test]
fn modified_arrows_ignore_app_cursor() {
    assert_eq!(
        enc_modes(with(Key::Up, false, false, true), app_cursor()),
        b"\x1b[1;5A"
    );
    assert_eq!(
        enc_modes(with(Key::Left, true, false, false), app_cursor()),
        b"\x1b[1;2D"
    );
}
#[test]
fn function_key_edges() {
    assert_eq!(encode_key(&k(Key::F(0)), InputModes::default()), None);
    assert_eq!(enc(with(Key::F(5), false, false, true)), b"\x1b[15;5~");
}
#[test]
fn shift_backspace_is_plain_del() {
    assert_eq!(enc(with(Key::Backspace, true, false, false)), [0x7f]);
}
#[test]
fn terminal_reports_newline_and_keypad_modes() {
    let mut t = Terminal::new(GridSize::new(20, 5), &TerminalConfig::default());
    assert!(!t.input_modes().newline_mode);
    t.advance(b"\x1b[20h");
    assert!(t.input_modes().newline_mode);
    assert!(!t.input_modes().app_keypad);
    t.advance(b"\x1b=");
    assert!(t.input_modes().app_keypad);
}
