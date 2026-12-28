use super::keys::{ControlKeys, KeyInput, KeyLparam, KeyMods};
use super::queue::Utf16Decoder;
use super::{MouseButton, MouseButtons, WindowEvent};

#[test]
fn decoder_combines_pairs_and_drops_lone_surrogates() {
    let mut d = Utf16Decoder::default();
    assert_eq!(d.push(0x61), Some('a'));
    assert_eq!(d.push(0xD83D), None);
    assert_eq!(d.push(0xDE00), Some('😀'));
    assert_eq!(d.push(0xDE00), None);
    assert_eq!(d.push(0xD83D), None);
    assert_eq!(d.push(0x62), Some('b'));
    assert_eq!(d.push(0xDE00), None, "the high surrogate was discarded");
    assert_eq!(d.push(0xD83D), None);
    assert_eq!(d.push(0xD83D), None, "a second high replaces the first");
    assert_eq!(d.push(0xDE00), Some('😀'));
}

#[test]
fn consecutive_resizes_coalesce_and_wakes_dedupe() {
    let mut q = super::EventQueue::default();
    for i in 1..=5 {
        q.push(WindowEvent::Resized {
            width_px: i,
            height_px: i,
        });
    }
    q.push(WindowEvent::Wake);
    q.push(WindowEvent::Resized {
        width_px: 9,
        height_px: 9,
    });
    q.push(WindowEvent::Wake);
    assert_eq!(
        q.pop(),
        Some(WindowEvent::Resized {
            width_px: 5,
            height_px: 5
        })
    );
    assert_eq!(q.pop(), Some(WindowEvent::Wake));
    assert_eq!(
        q.pop(),
        Some(WindowEvent::Resized {
            width_px: 9,
            height_px: 9
        })
    );
    assert_eq!(q.pop(), None);
}

#[test]
fn consecutive_moves_coalesce() {
    let mv = |x| WindowEvent::MouseMove {
        x,
        y: 0,
        mods: KeyMods::default(),
        buttons: MouseButtons::default(),
    };
    let mut q = super::EventQueue::default();
    q.push(mv(1));
    q.push(mv(2));
    assert_eq!(q.pop(), Some(mv(2)));
    assert_eq!(q.pop(), None);

    let down = WindowEvent::MouseDown {
        button: MouseButton::Left,
        x: 3,
        y: 0,
        mods: KeyMods::default(),
        clicks: 1,
    };
    q.push(mv(1));
    q.push(down.clone());
    q.push(mv(4));
    assert_eq!(q.pop(), Some(mv(1)));
    assert_eq!(q.pop(), Some(down));
    assert_eq!(q.pop(), Some(mv(4)));
    assert_eq!(q.pop(), None);
}

#[test]
fn lparam_fields() {
    let p = KeyLparam::parse(1 | (0x4B << 16) | (1 << 24) | (1 << 29) | (1 << 30));
    assert_eq!(
        p,
        KeyLparam {
            scan: 0x4B,
            extended: true,
            alt_context: true,
            repeat: true
        }
    );
    let p = KeyLparam::parse(1 | (0x1E << 16));
    assert!(!p.alt_context && !p.repeat && !p.extended);
}

#[test]
fn alt_gr_clears_ctrl_and_alt() {
    let m = KeyMods::resolve(true, true, true, true);
    assert_eq!(
        m,
        KeyMods {
            shift: true,
            ctrl: false,
            alt: false,
            alt_gr: true
        }
    );
    let m = KeyMods::resolve(false, true, true, false);
    assert!(m.ctrl && m.alt && !m.alt_gr);
}

#[test]
fn control_mask_matches_the_console() {
    assert_eq!(ControlKeys::default().mask(), 0);
    let all = ControlKeys {
        right_alt: true,
        left_alt: true,
        right_ctrl: true,
        left_ctrl: true,
        shift: true,
        num_lock: true,
        scroll_lock: true,
        caps_lock: true,
        extended: true,
    };
    assert_eq!(all.mask(), 0x1FF);
    let enhanced = ControlKeys {
        extended: true,
        ..ControlKeys::default()
    };
    assert_eq!(enhanced.mask(), 0x100);
}

#[test]
fn alt_gr_reports_right_alt_and_left_ctrl() {
    // Windows reports AltGr as Right Alt plus a synthesised Left Ctrl, and so does the
    // console's dwControlKeyState.
    let alt_gr = ControlKeys {
        right_alt: true,
        left_ctrl: true,
        ..ControlKeys::default()
    };
    assert_eq!(alt_gr.mask(), 0x01 | 0x08);
}

#[test]
fn debug_never_shows_typed_or_composed_text() {
    let events = [
        WindowEvent::ImeComposition {
            text: "secretkana".to_owned(),
            cursor: 3,
        },
        WindowEvent::ImeCommit("secret\u{306b}".to_owned()),
        WindowEvent::Text('Q'),
    ];
    let shown: Vec<String> = events.iter().map(|e| format!("{e:?}")).collect();
    assert_eq!(
        shown,
        [
            "ImeComposition { chars: 10, cursor: 3 }",
            "ImeCommit { chars: 7 }",
            "Text { chars: 1 }",
        ]
    );
    for s in &shown {
        assert!(!s.contains("secret") && !s.contains('Q'), "{s}");
    }
    assert_eq!(format!("{:?}", WindowEvent::ImeEnd), "ImeEnd");
    assert_eq!(
        format!("{:?}", WindowEvent::DpiChanged { dpi: 144 }),
        "DpiChanged { dpi: 144 }"
    );
    assert_eq!(
        format!(
            "{:?}",
            WindowEvent::CaptionHover(Some(crate::CaptionButton::Maximize))
        ),
        "CaptionHover(Some(Maximize))"
    );
    assert_eq!(
        format!("{:?}", WindowEvent::CaptionPressed(None)),
        "CaptionPressed(None)"
    );
    assert_eq!(
        format!("{:?}", WindowEvent::Maximized(true)),
        "Maximized(true)"
    );
}

#[test]
fn key_debug_never_shows_the_character() {
    let key = KeyInput {
        vk: 0x51,
        scan: 0x10,
        mods: KeyMods::default(),
        repeat: false,
        base_char: Some('Q'),
        extended: false,
        control: 0x10,
        unicode: Some('Q'),
    };
    for shown in [
        format!("{:?}", WindowEvent::Key(key)),
        format!("{:?}", WindowEvent::KeyUp(key)),
    ] {
        assert!(!shown.contains('Q') && !shown.contains('\''), "{shown}");
        assert!(shown.contains("has_unicode: true"), "{shown}");
    }
}

#[test]
fn consecutive_compositions_coalesce() {
    let comp = |text: &str| WindowEvent::ImeComposition {
        text: text.to_owned(),
        cursor: text.chars().count(),
    };
    let mut q = super::EventQueue::default();
    q.push(comp("k"));
    q.push(comp("ka"));
    q.push(WindowEvent::ImeCommit("か".to_owned()));
    q.push(comp("s"));
    q.push(WindowEvent::ImeEnd);
    assert_eq!(q.pop(), Some(comp("ka")));
    assert_eq!(q.pop(), Some(WindowEvent::ImeCommit("か".to_owned())));
    assert_eq!(q.pop(), Some(comp("s")));
    assert_eq!(q.pop(), Some(WindowEvent::ImeEnd));
    assert_eq!(q.pop(), None);
}

/// Security rule S31: with a dialog open nobody takes the events, and a client goes on asking.
#[test]
fn the_requests_of_a_client_that_wait_are_bounded() {
    use crate::access::{AccessAction, AccessId, AccessRequest, MAX_REQUESTS};
    let ask = |n| {
        WindowEvent::Access(AccessRequest {
            id: AccessId(n),
            action: AccessAction::Press,
        })
    };
    let mut q = super::EventQueue::default();
    for n in 0..500 {
        q.push(ask(n));
    }
    // What is not a request still gets in.
    q.push(WindowEvent::Wake);
    let taken: Vec<_> = std::iter::from_fn(|| q.pop()).collect();
    assert_eq!(taken.len(), MAX_REQUESTS + 1);
    assert_eq!(taken[0], ask(0));
    assert_eq!(taken[MAX_REQUESTS], WindowEvent::Wake);
    // Once they are taken there is room again.
    q.push(ask(1));
    assert_eq!(q.pop(), Some(ask(1)));
}
