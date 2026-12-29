//! What a client reads of the window.

use std::thread;
use std::time::Duration;

use dolf_uiprobe as ui_probe;

use super::common::access::{Reader, Seen};
use super::common::{Dolfterm, SPLIT_RIGHT};

/// The numbers of the control types (`UIA_*ControlTypeId`): the words depend on the language.
const BUTTON: i32 = 50_000;
const EDIT: i32 = 50_004;
const LIST_ITEM: i32 = 50_007;
const TAB_ITEM: i32 = 50_019;
const TEXT: i32 = 50_020;
const GROUP: i32 = 50_026;
const DOCUMENT: i32 = 50_030;
const WINDOW: i32 = 50_032;

/// Everything on the screen is inside what holds it, in screen pixels.
#[track_caller]
fn assert_nested(seen: &Seen) {
    for element in &seen.0 {
        let Some(parent) = element.parent.map(|i| &seen.0[i]) else {
            continue;
        };
        let ([l, t, r, b], [pl, pt, pr, pb]) = (element.rect, parent.rect);
        let inside = l >= pl && t >= pt && r <= pr && b <= pb;
        assert!(
            element.is("offscreen") || (inside && r > l && b > t),
            "{element:?} {:?} is out of {parent:?} {:?}",
            element.rect,
            parent.rect
        );
    }
}

#[test]
fn the_window_reads_as_a_tree_without_the_text_of_the_terminal() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    app.type_text(hwnd, "echo a password on the screen\r");
    app.run_title(hwnd, "SECOND");
    app.tab_command(hwnd, SPLIT_RIGHT);
    let reader = Reader::connect(&app, hwnd);
    let seen = reader.focused("two panes", |s| {
        s.count("terminal") == 2 && s.focused() == Some("terminal")
    });
    // For the report: `cargo test --test access -- --nocapture`.
    println!("{seen:?}");

    assert_eq!(seen.0[0].control_type, WINDOW);
    for (tag, kind) in [
        ("title-bar", GROUP),
        ("tab", TAB_ITEM),
        ("tab-close", BUTTON),
        ("close", BUTTON),
        ("sidebar-search", EDIT),
        ("session", LIST_ITEM),
        ("terminal", DOCUMENT),
        ("project", TEXT),
    ] {
        assert_eq!(seen.one(tag).control_type, kind, "{tag}");
    }
    let folder = app.work_dir().file_name().unwrap().to_owned();
    let folder = folder.to_str().unwrap();
    let named = seen.named("terminal", &format!("SECOND, {folder}"));
    assert!(!named.is("focused"), "{seen:?}");
    // Each one has its header, with its project and its buttons.
    let projects = seen.names("project");
    assert_eq!(projects.len(), 2, "{seen:?}");
    assert!(projects.iter().all(|name| name.ends_with(folder)));
    assert_eq!(seen.names("pane-split-right"), ["Split right"; 2]);
    assert_eq!(seen.names("pane-close"), ["Close pane"; 2]);
    assert_nested(&seen);
    let dump = format!("{seen:?}");
    assert!(!dump.contains("password"), "{dump}");

    // What is under a point is what is drawn there, once no other window covers it.
    let [l, t, r, b] = seen.one("new-tab").rect;
    let found = (0..20).any(|_| {
        reader.client.focus(seen.one("sidebar-search")).unwrap();
        thread::sleep(Duration::from_millis(100));
        reader
            .client
            .tag_at(l.midpoint(r), t.midpoint(b))
            .as_deref()
            == Some("new-tab")
    });
    assert!(found, "the button is not where it says");
    app.close(hwnd);
}

#[test]
fn a_window_of_another_process_is_refused() {
    let desktop = ui_probe::desktop_window();
    assert!(ui_probe::AccessClient::connect(desktop, std::process::id()).is_err());
}
