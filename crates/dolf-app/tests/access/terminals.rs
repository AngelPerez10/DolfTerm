//! Tabs, panes, the sidebar and the search bar, as a client works with them.

use std::time::Duration;

use dolf_uiprobe::{self as ui_probe, AccessChange, AccessClient, AccessElement};

use super::common::access::{Reader, Seen};
use super::common::fields::FIND;
use super::common::{Dolfterm, SPLIT_RIGHT};

const HEARD: Duration = Duration::from_secs(5);

fn is_selected(seen: &Seen, tag: &str, name: &str) -> bool {
    let named = |e: &&AccessElement| e.tag == tag && e.name.starts_with(name);
    seen.0.iter().any(|e| named(&e) && e.is("selected"))
}

#[test]
fn a_tab_is_chosen_and_closed_and_the_client_hears_it() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    let reader = Reader::connect(&app, hwnd);
    let listener = reader.client.listen().unwrap();
    // The focus is one for the whole desktop, and a client may hear only of the last of two
    // windows that take it at once. Then it comes and goes again.
    let hears_focus = |tag: &str| {
        let change = AccessChange::Focus(tag.to_owned());
        let heard = (0..4).any(|_| {
            reader.focused(tag, |s| s.focused() == Some(tag));
            let (_, found) = listener.wait_for(&change, HEARD);
            if !found {
                ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
                reader.wait("the focus stays", |s| s.focused().is_none());
            }
            found
        });
        assert!(heard, "the focus of {tag} was not heard");
    };
    reader.press("new-tab", |s| is_selected(s, "tab", "New session"));
    let chosen = AccessChange::Selected("tab".to_owned());
    let (heard, found) = listener.wait_for(&chosen, HEARD);
    assert!(found, "{heard:?}");
    hears_focus("prompt");

    let ready = |client: &AccessClient, s: &Seen| {
        let _ = client.select(s.named("tab", "READY"));
    };
    reader.ask("the first tab", ready, |s| is_selected(s, "tab", "READY"));
    hears_focus("terminal");
    let title = Dolfterm::wait_title(hwnd, HEARD, |t| t == "READY");
    assert!(title.is_ok(), "{title:?}");

    // The button of the other tab, which is not the active one.
    let close = |client: &AccessClient, s: &Seen| {
        let of_view = |e: &&AccessElement| {
            e.tag == "tab-close" && e.parent.is_some_and(|i| s.0[i].name == "New session")
        };
        if let Some(button) = s.0.iter().find(of_view) {
            let _ = client.press(button);
        }
    };
    let seen = reader.ask("the tab is still there", close, |s| s.count("tab") == 1);
    assert!(is_selected(&seen, "tab", "READY"));
    let gone = AccessChange::Children("tabs".to_owned());
    let (heard, found) = listener.wait_for(&gone, HEARD);
    assert!(found, "{heard:?}");
    app.close(hwnd);
}

#[test]
fn the_focus_goes_to_a_pane_and_so_does_the_window() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    app.tab_command(hwnd, SPLIT_RIGHT);
    let reader = Reader::connect(&app, hwnd);
    let first = |s: &Seen| s.named("terminal", "READY").is("focused");
    let seen = reader.focused("two panes", |s| {
        s.count("terminal") == 2 && s.focused() == Some("terminal")
    });
    assert!(!first(&seen), "the new pane has not the focus: {seen:?}");
    let focus = |client: &AccessClient, s: &Seen| {
        client.focus(s.named("terminal", "READY")).unwrap();
    };
    reader.ask("the focus did not move", focus, first);
    // The window says the title of the pane that gets the keys.
    let title = Dolfterm::wait_title(hwnd, HEARD, |t| t == "READY");
    assert!(title.is_ok(), "{title:?}");
    // A session of the sidebar takes its pane the same way.
    let other = |client: &AccessClient, s: &Seen| {
        let unselected = |e: &&AccessElement| e.tag == "session" && e.is("unselected");
        if let Some(session) = s.0.iter().find(unselected) {
            let _ = client.select(session);
        }
    };
    reader.ask("the session was not chosen", other, |s| {
        !s.named("terminal", "READY").is("focused") && s.focused() == Some("terminal")
    });
    app.close(hwnd);
}

#[test]
fn the_sidebar_filters_and_hides() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    let reader = Reader::connect(&app, hwnd);
    let seen = reader.write("sidebar-search", "no such agent");
    assert_eq!(seen.count("session"), 0, "{seen:?}");
    assert!(seen.find("sessions-note").is_some(), "{seen:?}");
    reader.write("sidebar-search", "rea");
    reader.wait("the session", |s| s.names("session") == ["READY"]);
    reader.write("sidebar-search", "");

    // Both at once: the tree is read in many calls, and may change between two of them.
    reader.press("sidebar-toggle", |s| {
        s.find("sidebar").is_none() && s.names("sidebar-toggle") == ["Show sidebar"]
    });
    app.close(hwnd);
}

#[test]
fn the_search_bar_finds_and_says_how_many() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    app.type_text(hwnd, "echo needle one&echo NEEDLE two\r");
    app.run_title(hwnd, "PRINTED");
    app.tab_command(hwnd, FIND);
    let reader = Reader::connect(&app, hwnd);
    reader.focused("the bar", |s| s.focused() == Some("find-text"));
    reader.write("find-text", "needle");
    let count = |s: &Seen| s.find("find-count").map(|e| e.name.clone());
    let first = reader.wait("the count", |s| {
        count(s).is_some_and(|c| c.starts_with("1 of "))
    });
    let first = count(&first);
    reader.press("find-previous", |s| count(s) != first);
    reader.press("find-close", |s| s.find("find").is_none());
    reader.focused("the terminal", |s| s.focused() == Some("terminal"));
    app.run_title(hwnd, "AFTER");
    app.close(hwnd);
}
