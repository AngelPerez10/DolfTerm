//! What assistive technology costs when nobody uses it: nothing (ARCHITECTURE.md §4.20).
//!
//! Alone in its binary: a client that follows the focus, as those of the `access` tests, makes
//! Windows ask every window that takes it.
#![cfg(debug_assertions)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::thread;
use std::time::Duration;

use common::access::Reader;
use common::{Dolfterm, NEW_TAB, PREV_TAB};

#[test]
fn nothing_is_built_until_a_client_asks_nor_at_rest() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    app.tab_command(hwnd, NEW_TAB);
    app.tab_command(hwnd, PREV_TAB);
    app.run_title(hwnd, "BUSY");
    let builds = app.fields(hwnd).num("access");
    thread::sleep(Duration::from_millis(200));
    if app.log_text().contains("accessibility client connected") {
        println!("not checked: this desktop has a client of its own");
    } else {
        assert_eq!(builds, 0);
    }

    let reader = Reader::connect(&app, hwnd);
    reader.wait("the tabs", |s| s.count("tab") == 2);
    assert!(app.fields(hwnd).num("access") >= 1);
    // With a client that listens, but nothing new to draw, there is nothing to tell.
    let _listener = reader.client.listen().unwrap();
    app.wait_stable_capture(hwnd, Duration::from_millis(500), Duration::from_secs(10))
        .expect("the window did not settle");
    // Another window that closes gives this one the focus, which is something to tell. That does
    // not happen five times in a row.
    let rests = || {
        let before = app.fields(hwnd).num("access");
        thread::sleep(Duration::from_millis(1200));
        app.fields(hwnd).num("access") == before
    };
    assert!((0..5).any(|_| rests()), "it is described again at rest");
    app.close(hwnd);
}
