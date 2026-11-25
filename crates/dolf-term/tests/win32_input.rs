use dolf_term::{
    ENHANCED_KEY, GridSize, LEFT_CTRL_PRESSED, Terminal, TerminalConfig, Win32Key, encode_win32_key,
};

fn term() -> Terminal {
    Terminal::new(GridSize::new(80, 24), &TerminalConfig::default())
}

fn key(vk: u16, scan: u16, unicode: u16, down: bool, control: u32) -> Win32Key {
    Win32Key {
        vk,
        scan,
        unicode,
        down,
        repeat: 1,
        control,
    }
}

#[test]
fn encodes_all_six_fields() {
    assert_eq!(
        encode_win32_key(&key(0x41, 0x1E, 'a' as u16, true, 0)),
        b"\x1b[65;30;97;1;0;1_"
    );
}

#[test]
fn encodes_key_up_and_ctrl_c() {
    assert_eq!(
        encode_win32_key(&key(0x43, 0x2E, 3, false, LEFT_CTRL_PRESSED)),
        b"\x1b[67;46;3;0;8;1_"
    );
}

#[test]
fn encodes_enhanced_numpad_enter() {
    assert_eq!(
        encode_win32_key(&key(0x0D, 0x1C, 13, true, ENHANCED_KEY)),
        b"\x1b[13;28;13;1;256;1_"
    );
}

#[test]
fn mode_follows_decset() {
    let mut t = term();
    assert!(!t.win32_input_mode());
    t.advance(b"\x1b[?9001h");
    assert!(t.win32_input_mode());
    t.advance(b"\x1b[?9001l");
    assert!(!t.win32_input_mode());
}

#[test]
fn mode_in_a_parameter_list() {
    let mut t = term();
    t.advance(b"\x1b[?1004;9001h");
    assert!(t.win32_input_mode());
    t.advance(b"\x1b[?25;9001;1l");
    assert!(!t.win32_input_mode());
}

#[test]
fn mode_switch_split_across_chunks() {
    let mut t = term();
    t.advance(b"\x1b[?90");
    t.advance(b"01h");
    assert!(t.win32_input_mode());
    let mut t = term();
    for b in b"\x1b[?9001h" {
        t.advance(&[*b]);
    }
    assert!(t.win32_input_mode());
}

#[test]
fn win32_mode_scanner_ignores_oversized_csi() {
    let mut t = term();
    let mut input = b"\x1b[?".to_vec();
    input.extend(std::iter::repeat_n(b'0', 100));
    input.extend(b"9001hafter");
    t.advance(&input);
    assert!(!t.win32_input_mode());
    assert!(t.screen_text().contains("after"));
}

#[test]
fn reset_turns_the_mode_off() {
    let mut t = term();
    t.advance(b"\x1b[?9001h");
    t.advance(b"\x1bc");
    assert!(!t.win32_input_mode());
}

#[test]
fn other_private_modes_do_not_toggle_it() {
    let mut t = term();
    t.advance(b"\x1b[?900h");
    assert!(!t.win32_input_mode());
    t.advance(b"\x1b[?19001h");
    assert!(!t.win32_input_mode());
    t.advance(b"\x1b[9001h");
    assert!(!t.win32_input_mode());
}

#[test]
fn scanner_does_not_alter_the_rendered_output() {
    let mut t = term();
    t.advance(b"a\x1b[?9001hb");
    assert_eq!(t.screen_text(), "ab");
}
