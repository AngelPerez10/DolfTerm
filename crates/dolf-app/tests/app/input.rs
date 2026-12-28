//! Keys, the clipboard, the selection and the wheel.

use std::thread;
use std::time::Duration;

use dolf_uiprobe as ui_probe;

use super::common;
use super::common::Dolfterm;
use super::support::{SHELL_START, type_keys, wait_host_file, wait_shell_ready};

#[cfg(debug_assertions)]
#[test]
fn triple_click_copies_the_line() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, "cls&echo DOLFMARK\r");
    let at = Dolfterm::first_cell(hwnd);
    let clip = app.host_dir().join("clipboard.txt");
    // Until the shell has cleared the screen, row 0 holds something else: try again.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let copied = loop {
        for _ in 0..3 {
            app.left_click(hwnd, at);
        }
        thread::sleep(Duration::from_millis(250));
        let text = std::fs::read_to_string(&clip).ok();
        if text.as_deref() == Some("DOLFMARK") || std::time::Instant::now() >= deadline {
            break text;
        }
    };
    assert_eq!(copied.as_deref(), Some("DOLFMARK"));
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn right_click_pastes_a_single_line() {
    let mut app = Dolfterm::launch_with_test_host(Some("title DOLFPASTE"));
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.right_click(hwnd, Dolfterm::first_cell(hwnd));
    // A line without a line break is pasted at once and runs only on Enter.
    app.type_text(hwnd, "\r");
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFPASTE");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert!(
        !app.host_dir().join("dialogs.log").exists(),
        "a single line needs no confirmation"
    );
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn multiline_paste_asks_and_cancel_sends_nothing() {
    let mut app = Dolfterm::launch_with_test_host(Some("title DOLFA\r\ntitle DOLFB\r\n"));
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let at = Dolfterm::first_cell(hwnd);
    // No `confirm-answer` file: the test host answers Cancel.
    app.right_click(hwnd, at);
    let log = wait_host_file(&app, "dialogs.log", Duration::from_secs(5), |t| {
        t == Some("confirm 2\n")
    });
    assert!(log.is_ok(), "dialogs.log: {log:?}");
    thread::sleep(Duration::from_secs(1));
    let title = ui_probe::window_text(hwnd);
    assert!(
        !title.contains("DOLFA") && !title.contains("DOLFB"),
        "a cancelled paste reached the shell: {title}"
    );
    std::fs::write(app.host_dir().join("confirm-answer"), "yes").unwrap();
    app.right_click(hwnd, at);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFB");
    assert!(title.is_ok(), "title stayed {title:?}");
    let log = std::fs::read_to_string(app.host_dir().join("dialogs.log")).unwrap();
    assert_eq!(log, "confirm 2\nconfirm 2\n");
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn paste_of_unavailable_clipboard_does_nothing() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let at = Dolfterm::first_cell(hwnd);
    // No clipboard text at all, then text that cannot be read (not UTF-8).
    app.right_click(hwnd, at);
    thread::sleep(Duration::from_millis(500));
    std::fs::write(app.host_dir().join("clipboard.txt"), [0xFF, 0xFE, 0x0D]).unwrap();
    app.right_click(hwnd, at);
    thread::sleep(Duration::from_millis(500));
    assert!(app.is_running());
    assert!(!app.host_dir().join("dialogs.log").exists());
    // The app still takes input.
    app.type_text(hwnd, "title DOLFALIVE\r");
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFALIVE");
    assert!(title.is_ok(), "title stayed {title:?}");
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn wheel_scrolls_the_history_and_typing_snaps_back() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, "for /l %i in (1,1,200) do @echo %i\r");
    let live = app
        .wait_stable_capture(hwnd, Duration::from_millis(700), Duration::from_secs(15))
        .expect("the output did not settle");
    app.wheel(hwnd, 120);
    let scrolled = app
        .wait_capture_other_than(hwnd, &live, Duration::from_secs(3))
        .expect("the wheel did not scroll the view");
    let scrolled = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(3))
        .unwrap_or(scrolled);
    // The letter is echoed on the prompt line, below the scrolled view: only a snap back to the
    // live screen makes it visible.
    app.type_text(hwnd, "x");
    assert!(
        app.wait_capture_change(hwnd, &scrolled, Duration::from_secs(3)),
        "typing did not bring the live screen back"
    );
    app.type_text(hwnd, "\rexit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

/// `ConPTY` asks for win32-input-mode (`CSI ? 9001 h`) as it starts, so typing reaches cmd as
/// win32 key records. Each posted key-down carries its character, and the `WM_CHAR` that
/// follows it must not be sent again: a doubled letter would change the title.
#[test]
fn win32_mode_typing_reaches_the_shell() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    // Characters without a key of their own (as an IME or Alt+numpad sends them), then keys.
    // A posted key's WM_CHAR arrives after its WM_KEYUP and is dropped as the key's own.
    app.type_text(hwnd, "title DOLFREADY\r");
    let ready = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "DOLFREADY");
    assert!(ready.is_ok(), "the shell did not answer: {ready:?}");
    // A posted key's character comes from the real keyboard state, so Caps Lock (which the test
    // must never toggle) may upper-case it. cmd takes `title` and `exit` in either case, and a
    // doubled or lost key still changes the title whatever its case.
    type_keys(&app, hwnd, "title dolfw32\r");
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| {
        t.eq_ignore_ascii_case("dolfw32")
    });
    assert!(title.is_ok(), "title stayed {title:?}");
    type_keys(&app, hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
    // The keys went the win32 way: the app saw the mode (the log holds no typed text).
    let log = app.log_text();
    assert!(
        log.contains("keyboard mode changed") && log.contains("win32=true"),
        "win32-input-mode was never used"
    );
    assert!(
        !log.to_ascii_lowercase().contains("dolfw32"),
        "typed text reached the log"
    );
}

#[test]
/// The bench's sequence: plain text, a posted Escape, then text with no key of its own. The
/// Escape's own `WM_CHAR` must be dropped, and the text after it must reach the shell.
fn text_after_a_posted_key_reaches_the_shell() {
    let app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, "title READY\r");
    let ready = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "READY");
    assert!(ready.is_ok(), "shell did not answer: {ready:?}");
    for _ in 0..20 {
        app.type_text(hwnd, "x");
        std::thread::sleep(Duration::from_millis(40));
    }
    ui_probe::post_key(hwnd, app.pid, 0x1B).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    app.type_text(hwnd, "title BENCH\r");
    let t = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "BENCH");
    assert!(
        t.is_ok(),
        "text after Escape was dropped: title stayed {t:?}"
    );
}

/// Runs `select` (posts to the app) until the test host's clipboard satisfies `ok`, for up to
/// 5 s; returns the last clipboard text.
#[cfg(debug_assertions)]
pub(super) fn select_until(
    app: &Dolfterm,
    select: impl Fn(),
    ok: impl Fn(Option<&str>) -> bool,
) -> Option<String> {
    let clip = app.host_dir().join("clipboard.txt");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        select();
        thread::sleep(Duration::from_millis(250));
        let text = std::fs::read_to_string(&clip).ok();
        if ok(text.as_deref()) || std::time::Instant::now() >= deadline {
            return text;
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn drag_from_pane_into_chrome_keeps_selecting() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.type_text(hwnd, "cls&echo DOLFMARK\r");
    let at = Dolfterm::first_cell(hwnd);
    // Above the pane, in the title bar, over the active tab.
    let bar = (at.0 + 120, 10);
    let copied = select_until(
        &app,
        || {
            app.left_down(hwnd, at);
            app.mouse_move(hwnd, (at.0 + 40, at.1), common::MK_LBUTTON);
            app.mouse_move(hwnd, bar, common::MK_LBUTTON);
            app.left_up(hwnd, bar);
        },
        |t| t.is_some_and(|t| !t.is_empty()),
    );
    assert!(
        copied.as_deref().is_some_and(|t| !t.is_empty()),
        "{copied:?}"
    );
    // The release over the tab was the drag's, not a click on the chrome.
    assert_eq!(app.count_children("cmd.exe"), 1);
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}
