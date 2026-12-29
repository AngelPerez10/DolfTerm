//! What Enter does, the note that says it, the send button and the permissions.

use dolf_render::{Color, TextStyle};

use super::*;

/// The note under the prompt, with `text` written in it.
fn note(m: &NewSessionModel, text: &str) -> (String, Color) {
    let (_, c) = with_prompt(m, 1000.0, text);
    let notes: Vec<_> = c
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Text {
                s,
                style: TextStyle::Small,
                c,
                r,
                ..
            } => Some((s.as_str(), *c, *r)),
            _ => None,
        })
        .collect();
    match notes.as_slice() {
        [("Enter", key_color, key), (caption, color, label)] => {
            assert_eq!(key_color, color);
            assert!((label.x - key.x - key.w - 8.0).abs() < 0.01);
            assert!((center(*label).1 - center(*key).1).abs() < 0.01);
            (format!("Enter {caption}"), *color)
        }
        [(text, color, _)] if !text.starts_with("Enter ") => ((*text).to_owned(), *color),
        _ => panic!("expected a single note with a separate Enter key where applicable: {notes:?}"),
    }
}

#[test]
fn the_note_says_what_enter_does() {
    let mut m = model();
    assert_eq!(note(&m, "").0, "Enter opens a terminal");
    assert_eq!(note(&m, "fix it").0, "Enter starts claude");
    m.permissions = Permissions::Full;
    assert_eq!(note(&m, "").0, "Enter opens a terminal");
    let full = (
        "Enter starts claude with full access".to_owned(),
        LIMIT_HIGH,
    );
    assert_eq!(note(&m, "fix it"), full);
    m.can_start = false;
    assert_eq!(note(&m, "").0, "Enter opens a terminal");
    let (text, color) = note(&m, "fix it");
    assert_eq!(text, "Open claude from a terminal");
    assert_ne!(color, LIMIT_HIGH);
    m.selected = None;
    assert_eq!(note(&m, "fix it").0, "No agent to ask");
}

#[test]
fn the_note_tells_what_the_user_may_not_expect() {
    let mut m = model();
    // Its own settings may allow everything.
    m.permissions = Permissions::Settings;
    assert_eq!(
        note(&m, "fix it").0,
        "Enter starts claude with its settings"
    );
    // The end of a paste may be missing.
    m.permissions = Permissions::Ask;
    assert_eq!(note(&m, &"a".repeat(3999)).0, "Enter starts claude");
    let full = "Enter starts claude. The prompt is full";
    assert_eq!(note(&m, &"a".repeat(4000)).0, full);
    // With a menu open, Enter does not start anything.
    m.menu = Some(Menu::Permissions);
    assert_eq!(note(&m, "fix it").0, "Enter closes the menu");
    m.menu = None;
    m.problem = Some(Problem::Folder);
    assert_eq!(note(&m, "fix it").0, "This folder cannot be used");
    m.problem = Some(Problem::Agent);
    assert_eq!(note(&m, "fix it").0, "claude did not start");
}

#[test]
fn the_permissions_are_seen_while_they_fit() {
    let mut m = model();
    for mode in Permissions::ALL {
        m.permissions = mode;
        // The narrowest pane: the smallest window with the sidebar.
        let (l, c) = drawn(&m, 356.0);
        assert!(l.permissions.w > 0.0 && c.has_text(mode.label()));
        assert_eq!(l.model.w, 0.0);
        let hit = l.hit(&m, center(l.permissions));
        assert_eq!(hit, Some(NewSessionHit::PermissionsSelector));
    }
    let (l, _) = drawn(&m, 1000.0);
    assert!(l.model.w > 0.0 && l.permissions.w > 0.0);
}

#[test]
fn enter_never_drops_what_the_user_wrote() {
    use PromptState::{Empty, Full, Written};
    let of = |prompt, can_start, menu| {
        NewSessionModel {
            can_start,
            prompt,
            menu,
            ..model()
        }
        .on_enter()
    };
    assert_eq!(of(Empty, true, None), OnEnter::OpenTerminal);
    assert_eq!(of(Empty, false, None), OnEnter::OpenTerminal);
    assert_eq!(of(Written, true, None), OnEnter::StartAgent);
    assert_eq!(of(Full, true, None), OnEnter::StartAgent);
    assert_eq!(of(Written, false, None), OnEnter::Nothing);
    // Choosing in a menu, nothing starts.
    assert_eq!(of(Written, true, Some(Menu::Agent)), OnEnter::CloseMenu);
    assert_eq!(of(Empty, true, Some(Menu::Permissions)), OnEnter::CloseMenu);
}

#[test]
fn the_send_button_is_in_the_prompt_and_off_without_an_agent() {
    let mut m = model();
    let (l, _) = drawn(&m, 1000.0);
    let (send, prompt) = (l.send, l.prompt);
    assert!(send.x > prompt.x && send.x + send.w < prompt.x + prompt.w);
    assert!(send.y > prompt.y && send.y + send.h < prompt.y + prompt.h);
    assert_eq!(l.hit(&m, center(send)), Some(NewSessionHit::Send));
    // The note stops before it.
    let (_, c) = with_prompt(&m, 1000.0, "fix it");
    let Some(Op::Text { r, .. }) = c.texts_of("starts claude").next() else {
        panic!("no note")
    };
    let Some(Op::Text { r: key, .. }) = c.texts_of("Enter").next() else {
        panic!("no key")
    };
    assert!(key.x + key.w < r.x && r.x + r.w <= send.x);
    m.can_start = false;
    assert_eq!(l.hit(&m, center(send)), Some(NewSessionHit::Prompt));
}

#[test]
fn the_permissions_menu_offers_the_three_modes() {
    let mut m = model();
    m.menu = Some(Menu::Permissions);
    let (l, c) = drawn(&m, 1000.0);
    assert_eq!(l.menu.len(), 3);
    for (mode, r) in Permissions::ALL.into_iter().zip(&l.menu) {
        let hit = l.hit(&m, center(*r));
        assert_eq!(hit, Some(NewSessionHit::PermissionsItem(mode)));
        assert!(c.has_text(mode.label()));
    }
    let on_selector = l.hit(&m, center(l.permissions));
    assert_eq!(on_selector, Some(NewSessionHit::PermissionsSelector));
    assert_eq!(l.hit(&m, center(l.agent)), None);
    // Full access stands out, chosen or not.
    let color_of = |label: &str| match c.texts_of(label).next() {
        Some(Op::Text { c, .. }) => *c,
        _ => panic!("{label}"),
    };
    assert_eq!(color_of("Full access"), LIMIT_HIGH);
    assert_ne!(color_of("Agent settings"), LIMIT_HIGH);
}

#[test]
fn the_permissions_menu_stays_in_the_column() {
    let mut m = model();
    m.permissions = Permissions::Full;
    m.menu = Some(Menu::Permissions);
    // From where the selector just fits to a wide pane.
    for w in 360..900_u16 {
        let (l, _) = drawn(&m, f32::from(w));
        for r in &l.menu {
            assert!(r.x >= l.column.x - 0.01, "{w}: {r:?}");
            assert!(r.x + r.w <= l.column.x + l.column.w + 0.01, "{w}: {r:?}");
        }
    }
}
