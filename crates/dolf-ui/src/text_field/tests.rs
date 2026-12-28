//! Tests of the text field: editing, moving, selecting and the limits (`shown` has what is on the
//! screen).

mod shown;

use dolf_render::{RectF, TextStyle};
use dolf_window::{KeyInput, KeyMods};

use super::keys::{
    VK_A, VK_BACK, VK_C, VK_DELETE, VK_DOWN, VK_END, VK_HOME, VK_INSERT, VK_LEFT, VK_RETURN,
    VK_RIGHT, VK_UP, VK_V, VK_X,
};
use super::{FieldKey, FieldLayout, TextField};
use crate::chrome::recorder::RecordingCanvas;
use crate::composition::Composition;
use shown::{drawn, texts};

fn key(vk: u16, mods: KeyMods) -> KeyInput {
    KeyInput {
        vk,
        scan: 0,
        mods,
        repeat: false,
        base_char: None,
        extended: false,
        control: 0,
        unicode: None,
    }
}

const NONE: KeyMods = KeyMods {
    shift: false,
    ctrl: false,
    alt: false,
    alt_gr: false,
};
const SHIFT: KeyMods = KeyMods {
    shift: true,
    ..NONE
};
const CTRL: KeyMods = KeyMods { ctrl: true, ..NONE };
const CTRL_SHIFT: KeyMods = KeyMods {
    shift: true,
    ctrl: true,
    ..NONE
};

fn field(text: &str) -> TextField {
    let mut f = TextField::single_line(1000);
    f.insert(text);
    f
}

fn area(text: &str) -> TextField {
    let mut f = TextField::multi_line(1000);
    f.insert(text);
    f
}

/// 10 characters of the Body style (7 DIP each) and the caret.
const RECT: RectF = RectF {
    x: 100.0,
    y: 50.0,
    w: 71.0,
    h: 54.0,
};

fn lay(f: &TextField, last: Option<&FieldLayout>) -> FieldLayout {
    let mut c = RecordingCanvas::new(1.0);
    FieldLayout::compute(&mut c, f, RECT, TextStyle::Body, last)
}

fn press(f: &mut TextField, vk: u16, mods: KeyMods) -> FieldKey {
    let layout = lay(f, None);
    f.on_key(&key(vk, mods), Some(&layout))
}

fn compose(f: &mut TextField, text: &str, cursor: usize) {
    f.set_composition(Some(Composition {
        text: text.to_owned(),
        cursor,
    }));
}

// ---- Editing --------------------------------------------------------------------------------

#[test]
fn typing_inserts_at_the_caret() {
    let mut f = field("ac");
    press(&mut f, VK_LEFT, NONE);
    assert!(f.insert("b"));
    assert_eq!((f.text(), f.cursor()), ("abc", 2));
}

#[test]
fn insert_replaces_the_selection() {
    let mut f = field("hello world");
    f.on_key(&key(VK_LEFT, CTRL_SHIFT), None);
    assert_eq!(f.selected(), "world");
    assert!(f.insert("you"));
    assert_eq!((f.text(), f.selection()), ("hello you", None));
}

#[test]
fn controls_and_bidi_controls_never_enter() {
    let mut f = field("a\u{0}\u{1b}[2J\u{7f}\u{9b}b\u{202e}c\u{2066}\u{200f}\u{61c}d");
    assert_eq!(f.text(), "a[2Jbcd");
    assert!(!f.insert("\u{1}\u{202a}"), "nothing left to insert");
    // Zero-width joiners build one emoji out of several: they stay.
    let family = "\u{1F468}\u{200D}\u{1F469}";
    f.clear();
    f.insert(family);
    assert_eq!(f.text(), family);
}

/// A pasted prompt cannot tell an agent what the user does not see.
#[test]
fn what_nobody_sees_never_enters() {
    let hidden: String = "ignore".chars().map(tag).collect();
    for unseen in [
        hidden.as_str(),
        "\u{200b}",
        "\u{2060}\u{2063}",
        "\u{feff}",
        "\u{e0100}",
        "\u{180e}",
    ] {
        assert_eq!(field(&format!("a{unseen}b")).text(), "ab", "{unseen:?}");
    }
    // Words of other scripts and emoji are written with these.
    let seen = "\u{645}\u{6cc}\u{200c}\u{62e} \u{2764}\u{fe0f} e\u{301}";
    assert_eq!(field(seen).text(), seen);
}

/// The invisible twin of an ASCII character.
fn tag(c: char) -> char {
    char::from_u32(0xE0000 + u32::from(c)).unwrap()
}

#[test]
fn line_breaks_are_kept_only_by_a_field_of_several_lines() {
    assert_eq!(field("a\r\nb\rc\nd\te").text(), "a b c d e");
    assert_eq!(area("a\r\nb\rc\nd\te").text(), "a\nb\nc\nd e");
}

#[test]
fn an_insert_that_only_drops_controls_keeps_the_selection() {
    let mut f = field("abc");
    f.select_all();
    assert!(!f.insert("\u{1}"));
    assert_eq!((f.text(), f.selected()), ("abc", "abc"));
}

#[test]
fn the_limit_counts_characters_and_never_splits_one() {
    let mut f = TextField::single_line(4);
    f.insert("abcdef");
    assert_eq!(f.text(), "abcd");
    assert!(!f.insert("x"));
    f.select_all();
    f.insert("ab");
    // A letter with its accent does not fit whole, so neither enters... but one "c" does.
    f.insert("ce\u{301}");
    assert_eq!(f.text(), "abc");
}

#[test]
fn backspace_and_delete_take_a_whole_grapheme() {
    let mut f = field("ae\u{301}\u{1F468}\u{200D}\u{1F469}");
    assert_eq!(press(&mut f, VK_BACK, NONE), FieldKey::Edited);
    assert_eq!(f.text(), "ae\u{301}");
    assert_eq!(press(&mut f, VK_BACK, NONE), FieldKey::Edited);
    assert_eq!(f.text(), "a");
    press(&mut f, VK_HOME, NONE);
    assert_eq!(press(&mut f, VK_BACK, NONE), FieldKey::Moved);
    assert_eq!(press(&mut f, VK_DELETE, NONE), FieldKey::Edited);
    assert!(f.is_empty());
    assert_eq!(press(&mut f, VK_DELETE, NONE), FieldKey::Moved);
}

#[test]
fn ctrl_backspace_and_ctrl_delete_take_a_word() {
    let mut f = field("git commit -m");
    press(&mut f, VK_BACK, CTRL);
    assert_eq!(f.text(), "git commit -");
    press(&mut f, VK_BACK, CTRL);
    assert_eq!(f.text(), "git commit ");
    press(&mut f, VK_BACK, CTRL);
    assert_eq!(f.text(), "git ");
    press(&mut f, VK_HOME, NONE);
    press(&mut f, VK_DELETE, CTRL);
    assert_eq!(f.text(), "");
}

#[test]
fn deleting_the_selection_ignores_the_direction() {
    for vk in [VK_BACK, VK_DELETE] {
        let mut f = field("abcd");
        press(&mut f, VK_LEFT, SHIFT);
        press(&mut f, VK_LEFT, SHIFT);
        assert_eq!(press(&mut f, vk, NONE), FieldKey::Edited);
        assert_eq!((f.text(), f.cursor()), ("ab", 2));
    }
}

#[test]
fn a_mark_left_after_a_deletion_never_splits_the_caret() {
    // Deleting "b" leaves the accent on "a": the caret goes after both.
    let mut f = field("ab\u{301}c");
    f.on_key(&key(VK_HOME, NONE), None);
    f.on_key(&key(VK_RIGHT, NONE), None);
    f.insert("x");
    f.on_key(&key(VK_BACK, NONE), None);
    assert_eq!((f.text(), f.cursor()), ("ab\u{301}c", 1));
    f.insert("\u{301}");
    assert_eq!(f.cursor(), 3);
}

#[test]
fn clear_empties_the_field() {
    let mut f = field("abc");
    assert!(f.clear());
    assert!(!f.clear());
    assert_eq!((f.text(), f.cursor()), ("", 0));
}

// ---- Moving and selecting -------------------------------------------------------------------

#[test]
fn arrows_move_by_grapheme_and_stop_at_the_ends() {
    let mut f = field("ae\u{301}b");
    let mut seen = vec![f.cursor()];
    for _ in 0..4 {
        press(&mut f, VK_LEFT, NONE);
        seen.push(f.cursor());
    }
    assert_eq!(seen, [5, 4, 1, 0, 0]);
    for _ in 0..4 {
        press(&mut f, VK_RIGHT, NONE);
    }
    assert_eq!(f.cursor(), 5);
}

#[test]
fn an_arrow_without_shift_drops_the_selection_at_its_edge() {
    let mut f = field("abcd");
    f.select_all();
    press(&mut f, VK_LEFT, NONE);
    assert_eq!((f.cursor(), f.selection()), (0, None));
    f.select_all();
    press(&mut f, VK_RIGHT, NONE);
    assert_eq!((f.cursor(), f.selection()), (4, None));
}

#[test]
fn ctrl_arrows_move_by_word() {
    let mut f = field("cargo test --all  x");
    let mut left = Vec::new();
    while f.cursor() > 0 {
        press(&mut f, VK_LEFT, CTRL);
        left.push(f.cursor());
    }
    assert_eq!(left, [18, 13, 11, 6, 0]);
    let mut right = Vec::new();
    while f.cursor() < f.text().len() {
        press(&mut f, VK_RIGHT, CTRL);
        right.push(f.cursor());
    }
    assert_eq!(right, [6, 11, 13, 18, 19]);
}

#[test]
fn shift_extends_and_shrinks_the_selection() {
    let mut f = field("one two");
    press(&mut f, VK_HOME, NONE);
    press(&mut f, VK_RIGHT, SHIFT);
    press(&mut f, VK_RIGHT, SHIFT);
    assert_eq!(f.selected(), "on");
    press(&mut f, VK_LEFT, SHIFT);
    assert_eq!(f.selected(), "o");
    press(&mut f, VK_END, SHIFT);
    assert_eq!(f.selected(), "one two");
    press(&mut f, VK_HOME, SHIFT);
    assert_eq!(f.selection(), None);
    press(&mut f, VK_RIGHT, CTRL_SHIFT);
    assert_eq!(f.selected(), "one ");
}

#[test]
fn ctrl_a_selects_everything() {
    let mut f = field("one two");
    assert_eq!(press(&mut f, VK_A, CTRL), FieldKey::Moved);
    assert_eq!(f.selected(), "one two");
}

#[test]
fn clipboard_keys_are_asked_of_the_caller() {
    let mut f = field("abc");
    for (vk, mods, want) in [
        (VK_C, CTRL, FieldKey::Copy),
        (VK_C, CTRL_SHIFT, FieldKey::Copy),
        (VK_INSERT, CTRL, FieldKey::Copy),
        (VK_X, CTRL, FieldKey::Cut),
        (VK_DELETE, SHIFT, FieldKey::Cut),
        (VK_V, CTRL, FieldKey::Paste),
        (VK_V, CTRL_SHIFT, FieldKey::Paste),
        (VK_INSERT, SHIFT, FieldKey::Paste),
    ] {
        assert_eq!(press(&mut f, vk, mods), want, "{vk:#x} {mods:?}");
    }
    assert_eq!(f.text(), "abc", "the caller does the work");
}

#[test]
fn other_keys_are_not_the_fields() {
    let alt_gr = KeyMods {
        alt_gr: true,
        ..NONE
    };
    let alt = KeyMods { alt: true, ..NONE };
    let mut f = field("abc");
    for (vk, mods) in [
        (VK_RETURN, NONE),
        (VK_RETURN, SHIFT),
        (0x1B, NONE),
        (VK_C, NONE),
        // AltGr+V types a character in some layouts; Alt+arrows move between panes.
        (VK_V, alt_gr),
        (VK_LEFT, alt),
        (VK_UP, NONE),
        (VK_DOWN, NONE),
        (0x72, NONE),
    ] {
        assert_eq!(
            press(&mut f, vk, mods),
            FieldKey::Ignored,
            "{vk:#x} {mods:?}"
        );
    }
    assert_eq!((f.text(), f.cursor()), ("abc", 3));
}

#[test]
fn shift_enter_breaks_the_line_only_in_a_field_of_several() {
    let mut f = area("ab");
    assert_eq!(press(&mut f, VK_RETURN, SHIFT), FieldKey::Edited);
    assert_eq!(f.text(), "ab\n");
    assert_eq!(press(&mut f, VK_RETURN, NONE), FieldKey::Ignored);
}

// ---- Several lines --------------------------------------------------------------------------

#[test]
fn lines_wrap_after_a_space_or_inside_a_long_word() {
    // 10 characters fit.
    let f = area("aaa bbb ccc\nabcdefghijklm");
    assert_eq!(
        texts(&drawn(&lay(&f, None), false)),
        ["ccc", "abcdefghij", "klm"],
        "three lines fit, the caret's last"
    );
    let mut f = f;
    f.on_key(&key(VK_HOME, CTRL), None);
    assert_eq!(
        texts(&drawn(&lay(&f, None), false)),
        ["aaa bbb", "ccc", "abcdefghij"]
    );
}

#[test]
fn up_and_down_keep_the_column() {
    let mut f = area("abcdef\nab\nabcdef");
    press(&mut f, VK_LEFT, NONE);
    assert_eq!(f.cursor(), 15);
    // A layout of the same text each time, so the column kept is the field's.
    press(&mut f, VK_UP, NONE);
    assert_eq!(f.cursor(), 9, "the end of the short line");
    press(&mut f, VK_UP, NONE);
    assert_eq!(f.cursor(), 5, "the column it started in");
    press(&mut f, VK_UP, NONE);
    assert_eq!(f.cursor(), 0, "above the first line: the start");
    press(&mut f, VK_END, CTRL);
    press(&mut f, VK_DOWN, SHIFT);
    assert_eq!((f.cursor(), f.selection()), (16, None));
    press(&mut f, VK_UP, SHIFT);
    assert_eq!(f.selection(), Some(9..16));
}

#[test]
fn home_and_end_stay_in_the_drawn_line() {
    let mut f = area("aaa bbb ccc\nxyz");
    f.on_key(&key(VK_HOME, CTRL), None);
    press(&mut f, VK_END, NONE);
    // The wrapped line holds "aaa bbb ": its last position is before the space.
    assert_eq!(f.cursor(), 7);
    press(&mut f, VK_RIGHT, NONE);
    press(&mut f, VK_END, NONE);
    assert_eq!(f.cursor(), 11);
    press(&mut f, VK_HOME, NONE);
    assert_eq!(f.cursor(), 8);
    // Without a layout of this text: between line breaks.
    f.on_key(&key(VK_HOME, NONE), None);
    assert_eq!(f.cursor(), 0);
    f.on_key(&key(VK_END, NONE), None);
    assert_eq!(f.cursor(), 11);
}

#[test]
fn a_layout_of_another_text_is_never_used() {
    let old = lay(&area("a\nb\nc\nd\ne\nf"), None);
    let mut f = area("\u{e9}\u{e9}");
    for vk in [VK_UP, VK_DOWN, VK_HOME, VK_END] {
        f.on_key(&key(vk, NONE), Some(&old));
        assert!(f.text().is_char_boundary(f.cursor()));
    }
    f.on_down((101.0, 90.0), 1, false, &old);
    assert!(f.text().is_char_boundary(f.cursor()));
}

// ---- S27 ------------------------------------------------------------------------------------

#[test]
fn debug_never_shows_the_text() {
    let mut f = field("secret");
    compose(&mut f, "hidden", 1);
    let layout = lay(&f, None);
    let shown = format!("{f:?} {layout:?}");
    assert!(
        !shown.contains("secret") && !shown.contains("hidden"),
        "{shown}"
    );
    assert!(shown.contains("len: 6"), "{shown}");
}

#[test]
fn any_mix_of_keys_and_text_keeps_the_caret_between_characters() {
    use unicode_segmentation::UnicodeSegmentation;

    const TEXTS: [&str; 8] = [
        "a",
        "\u{301}",
        "\u{1F468}\u{200D}\u{1F469}",
        " ",
        "\n",
        "\u{1F1EA}",
        "\u{1F1F8}",
        "word \u{65e5}\u{672c}",
    ];
    const KEYS: [u16; 8] = [
        VK_LEFT, VK_RIGHT, VK_HOME, VK_END, VK_UP, VK_DOWN, VK_BACK, VK_DELETE,
    ];
    let mut f = TextField::multi_line(40);
    let mut layout = lay(&f, None);
    // A fixed sequence of pseudo-random steps (xorshift).
    let mut seed = 0x2545_f491_u32;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % n
    };
    for step in 0..5_000 {
        match next(5) {
            0 | 1 => {
                f.insert(TEXTS[next(TEXTS.len())]);
            }
            2 | 3 => {
                let mods = [NONE, SHIFT, CTRL, CTRL_SHIFT][next(4)];
                f.on_key(&key(KEYS[next(KEYS.len())], mods), Some(&layout));
            }
            _ => {
                #[allow(clippy::cast_precision_loss)]
                let p = (90.0 + next(90) as f32, 40.0 + next(70) as f32);
                f.on_down(p, 1, next(2) == 0, &layout);
            }
        }
        // Sometimes the next step works with a layout of an older text.
        if next(3) > 0 {
            layout = lay(&f, Some(&layout));
        }
        let on_boundary = |at: usize| {
            at == f.text().len() || f.text().grapheme_indices(true).any(|(i, _)| i == at)
        };
        let ends = f.selection().unwrap_or(f.cursor()..f.cursor());
        assert!(
            on_boundary(f.cursor()) && on_boundary(ends.start) && on_boundary(ends.end),
            "step {step}: {f:?}"
        );
        assert!(f.text().chars().count() <= 40, "step {step}");
    }
}
