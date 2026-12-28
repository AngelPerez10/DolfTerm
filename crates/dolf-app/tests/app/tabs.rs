//! Several tabs.

use std::thread;
use std::time::Duration;

use dolf_render::RectF;
use dolf_uiprobe as ui_probe;

use super::common;
use super::common::{CLOSE_TAB, Dolfterm, NEW_TAB, NEXT_TAB, PREV_TAB};
use super::support::{SHELL_START, two_titled_tabs, wait_line, wait_shell_ready, wait_tab_ready};

#[cfg(debug_assertions)]
#[test]
fn new_tab_command_starts_a_second_shell() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    // The new tab is active: the first one's title is no longer shown.
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t != "DOLFREADY");
    assert!(title.is_ok(), "title stayed {title:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    let status = app
        .wait_exit(Duration::from_secs(8))
        .expect("no exit after WM_CLOSE");
    assert_eq!(status.code(), Some(0));
}

#[test]
fn test_command_is_ignored_without_test_host() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    for cmd in [NEW_TAB, NEW_TAB, NEXT_TAB, CLOSE_TAB] {
        app.tab_command(hwnd, cmd);
    }
    // Nothing is expected to happen, so there is no event to wait for: give a second shell
    // time to appear.
    thread::sleep(Duration::from_secs(2));
    assert_eq!(app.count_children("cmd.exe"), 1);
    assert!(app.is_running(), "a test command closed the app");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn exit_in_one_tab_keeps_the_others() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "DOLFTWO");
    app.type_text(hwnd, "exit\r");
    assert_eq!(
        app.wait_children("cmd.exe", 1, Duration::from_secs(8)),
        Ok(())
    );
    // The first tab is active again, and the app still runs.
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert!(app.is_running());
    app.type_text(hwnd, "exit\r");
    let status = app
        .wait_exit(Duration::from_secs(8))
        .expect("the app did not exit with its last tab");
    assert_eq!(status.code(), Some(0));
}

#[cfg(debug_assertions)]
#[test]
fn window_title_follows_the_active_tab() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    wait_tab_ready(&app, hwnd, "uno");
    assert_eq!(ui_probe::window_text(hwnd), "uno — DolfTerm");
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "dos");
    app.tab_command(hwnd, NEXT_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "uno");
    assert!(title.is_ok(), "NextTab: title stayed {title:?}");
    assert!(ui_probe::window_text(hwnd).contains("uno"));
    app.tab_command(hwnd, PREV_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "dos");
    assert!(title.is_ok(), "PrevTab: title stayed {title:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn background_tab_output_is_acknowledged() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    // Plenty of output from the first tab, most of it while it is in the background; the file
    // shows that its shell went on to the end meanwhile.
    let done = app.work_dir().join("bg-done.txt");
    app.type_text(
        hwnd,
        "(for /l %i in (1,1,3000) do @echo %i)&echo finished>bg-done.txt\r",
    );
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "DOLFTWO");
    let finished = wait_line(&done, Duration::from_secs(30));
    assert_eq!(
        finished.as_deref(),
        Some("finished"),
        "the background tab stalled"
    );
    app.tab_command(hwnd, PREV_TAB);
    app.type_text(hwnd, "title fin\r");
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(10), |t| t == "fin");
    assert!(title.is_ok(), "title stayed {title:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn close_tab_command_closes_only_the_active() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "DOLFTWO");
    app.tab_command(hwnd, CLOSE_TAB);
    assert_eq!(
        app.wait_children("cmd.exe", 1, Duration::from_secs(8)),
        Ok(())
    );
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert!(app.is_running(), "closing one tab closed the window");
    // Closing the last tab closes the window.
    app.tab_command(hwnd, CLOSE_TAB);
    let status = app
        .wait_exit(Duration::from_secs(8))
        .expect("closing the last tab did not close the window");
    assert_eq!(status.code(), Some(0));
}

// Open terminal saves state.toml: only with the test host, which keeps it in its directory.
#[cfg(debug_assertions)]
#[test]
fn clicking_plus_opens_a_tab() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    let l = app.chrome(hwnd, 1, true);
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, l.new_tab));
    // `+` opens the New session view (E9), which starts no shell by itself.
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "New session");
    assert!(title.is_ok(), "{title:?}");
    assert_eq!(app.count_children("cmd.exe"), 1);
    let view = app.new_session_points(hwnd, 2);
    app.chrome_click(hwnd, view.open_terminal);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[test]
fn unfocused_click_on_plus_opens_nothing() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    let l = app.chrome(hwnd, 1, true);
    let plus = Dolfterm::center_px(hwnd, l.new_tab);
    // As if the window were in the background (security rule S20): the click is refused.
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_click(hwnd, plus);
    thread::sleep(Duration::from_millis(1500));
    assert_ne!(
        common::tab_title(&ui_probe::window_text(hwnd)),
        "New session",
        "an unfocused click opened a tab"
    );
    // The same click with the focus opens one, so the focus was what refused it.
    app.chrome_click(hwnd, plus);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "New session");
    assert!(title.is_ok(), "{title:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn clicking_a_tab_activates_it() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_titled_tabs(&app, hwnd);
    let l = app.chrome(hwnd, 2, true);
    // The left half: a hovered tab shows its close square on the right.
    let first = RectF {
        w: l.tabs[0].w / 2.0,
        ..l.tabs[0]
    };
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, first));
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "uno");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert_eq!(app.count_children("cmd.exe"), 2);
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn clicking_tab_close_closes_it() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_titled_tabs(&app, hwnd);
    let l = app.chrome(hwnd, 2, true);
    // The active tab (the second) shows its close glyph.
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, l.tab_close[1]));
    assert_eq!(
        app.wait_children("cmd.exe", 1, Duration::from_secs(8)),
        Ok(())
    );
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "uno");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert!(app.is_running());
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[test]
fn ctrl_c_interrupts_a_program() {
    // A key with `Ctrl` cannot be posted to a window, so the console itself sends the event.
    const SEND_CTRL_C: &str = concat!(
        "start /b powershell -NoProfile -Command \"Add-Type -Name K -Namespace W ",
        "-MemberDefinition '[DllImport(\\\"kernel32.dll\\\")] public static extern bool ",
        "GenerateConsoleCtrlEvent(uint e, uint g);'; Start-Sleep 1; ",
        "[W.K]::GenerateConsoleCtrlEvent(0, 0)\"\r"
    );
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, SEND_CTRL_C);
    app.type_text(hwnd, "ping -n 60 127.0.0.1 >nul\r");
    // `Ctrl+C` also throws away what was typed ahead: ask until the shell answers.
    let free = (0..20).any(|_| {
        app.type_text(hwnd, "title FREE\r");
        Dolfterm::wait_title(hwnd, Duration::from_secs(1), |t| t == "FREE").is_ok()
    });
    assert!(free, "ping was not interrupted");
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}
