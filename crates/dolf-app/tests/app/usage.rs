//! The Agent usage view.

use std::thread;
use std::time::Duration;

use dolf_render::RectF;
use dolf_ui::chrome::theme::{self, OUTPUT_BAR};
use dolf_uiprobe as ui_probe;

use super::common;
use super::common::{CLOSE_TAB, Dolfterm, PREV_TAB};
use super::support::{changed_inside, near_color, pixel, wait_shell_ready};

// Agent usage: the title bar's chart icon opens the one Agent usage tab. Real runs show the
// empty state; the sample data exists only in debug builds with `--dev-usage-fixture` (S24).

/// How many 3 x 3 blocks of solid `OUTPUT_BAR` colour `shot` has inside the DIP rectangle `r`:
/// the output bars of TOKENS BY DAY (text in that colour is too thin for a solid block).
fn output_bar_blocks(hwnd: isize, shot: &ui_probe::Capture, r: RectF) -> usize {
    let s = common::scale(hwnd);
    let (x0, y0) = (common::px(r.x * s), common::px(r.y * s));
    let x1 = common::px((r.x + r.w) * s).min(i32::try_from(shot.width).unwrap()) - 2;
    let y1 = common::px((r.y + r.h) * s).min(i32::try_from(shot.height).unwrap()) - 2;
    let bar = |p| near_color(pixel(shot, p), OUTPUT_BAR.0);
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| (0..3).all(|dy| (0..3).all(|dx| bar((x + dx, y + dy)))))
        .count()
}

/// Clicks the title bar's Agent usage icon (`tabs` tabs open) and waits for its tab; returns the
/// settled capture.
#[cfg(debug_assertions)]
fn open_usage_view(app: &Dolfterm, hwnd: isize, tabs: usize) -> ui_probe::Capture {
    let icon = app.chrome(hwnd, tabs, true).usage;
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, icon));
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "Agent usage");
    assert!(title.is_ok(), "the Agent usage tab did not open: {title:?}");
    app.wait_stable_capture(hwnd, Duration::from_millis(500), Duration::from_secs(10))
        .expect("the Agent usage view did not settle")
}

#[cfg(debug_assertions)]
#[test]
fn usage_view_shows_the_empty_state_in_real_runs() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let terminal = app
        .wait_stable_capture(hwnd, Duration::from_millis(500), Duration::from_secs(10))
        .expect("the window did not settle");
    let icon = app.chrome(hwnd, 1, true).usage;
    // As if the window were in the background (S20): the click opens nothing.
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_click(hwnd, Dolfterm::center_px(hwnd, icon));
    thread::sleep(Duration::from_millis(1000));
    assert_eq!(
        common::tab_title(&ui_probe::window_text(hwnd)),
        "DOLFREADY",
        "an unfocused click opened Agent usage"
    );
    let usage = open_usage_view(&app, hwnd, 1);
    let pane = app.chrome(hwnd, 2, true).pane;
    assert!(
        changed_inside(hwnd, &terminal, &usage, pane),
        "the pane still shows the terminal"
    );
    assert_eq!(
        output_bar_blocks(hwnd, &usage, pane),
        0,
        "the empty state drew output bars"
    );
    // Clicking the icon again activates the same tab: still two tabs, so closing one leaves the
    // window open.
    app.tab_command(hwnd, PREV_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "{title:?}");
    open_usage_view(&app, hwnd, 2);
    app.tab_command(hwnd, CLOSE_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "{title:?}");
    assert!(app.is_running(), "a second Agent usage tab was opened");
    app.tab_command(hwnd, CLOSE_TAB);
    assert!(app.wait_exit().is_some(), "more than one tab was left");
}

#[cfg(debug_assertions)]
#[test]
fn usage_view_with_fixture_draws_data() {
    let mut app = Dolfterm::launch_with_test_host_and(None, &["--dev-usage-fixture"]);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let usage = open_usage_view(&app, hwnd, 1);
    let l = app.chrome(hwnd, 2, true);
    assert!(
        output_bar_blocks(hwnd, &usage, l.pane) > 20,
        "no output bars in the pane"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

/// A Claude Code response of now, as its log has it, with `output` tokens written.
#[cfg(debug_assertions)]
fn claude_log(id: &str, output: u64) -> String {
    // The start of the current UTC day: always past, and within the 7 days the view starts with.
    let now = std::time::SystemTime::now();
    let secs = now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let (year, month, of_month) = dolf_usage::date_of(i32::try_from(secs / 86_400).unwrap());
    format!(
        r#"{{"message":{{"model":"claude-opus-5-6","id":"{id}","role":"assistant","content":[],"usage":{{"input_tokens":1000,"output_tokens":{output}}}}},"requestId":"r","type":"assistant","timestamp":"{year}-{month:02}-{of_month:02}T00:00:01Z"}}"#
    )
}

#[cfg(debug_assertions)]
#[test]
fn usage_view_shows_what_the_agents_logs_say() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    // The home of the test, never the user's.
    let project = app.host_dir().join(r"home\.claude\projects\secret-project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("one.jsonl"), claude_log("a", 500)).unwrap();
    let usage = open_usage_view(&app, hwnd, 1);
    let pane = app.chrome(hwnd, 2, true).pane;
    assert!(
        output_bar_blocks(hwnd, &usage, pane) > 20,
        "no output bars in the pane"
    );
    // F5 reads what was written since.
    std::fs::write(project.join("two.jsonl"), claude_log("b", 90_000)).unwrap();
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    ui_probe::post_key(hwnd, app.pid, common::VK_F5).unwrap();
    assert!(
        app.wait_capture_change(hwnd, &usage, Duration::from_secs(5)),
        "F5 did not read the logs again"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
    // The sums are kept beside the test's state, and neither they nor the log tell the project,
    // the file or the model.
    let kept = std::fs::read_to_string(app.host_dir().join("usage.json")).unwrap();
    assert!(!kept.contains("secret") && !kept.contains("one.jsonl"));
    let log = app.log_text();
    assert!(
        log.contains("agent logs read"),
        "the reading was not logged"
    );
    assert!(!log.contains("secret-project") && !log.contains("claude-opus"));
}

#[cfg(debug_assertions)]
#[test]
fn agent_usage_can_be_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    let host = dir.path().join("host");
    let project = host.join(r"home\.claude\projects\p");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("one.jsonl"), claude_log("a", 500)).unwrap();
    let host = host.to_str().unwrap().to_owned();
    let mut app = Dolfterm::launch_in(
        dir,
        "agent_usage = false\n",
        &["--test-host-dir", host.as_str()],
    );
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let usage = open_usage_view(&app, hwnd, 1);
    let pane = app.chrome(hwnd, 2, true).pane;
    assert_eq!(output_bar_blocks(hwnd, &usage, pane), 0);
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
    assert!(!app.host_dir().join("usage.json").exists());
    assert!(!app.log_text().contains("agent logs read"));
}

#[cfg(debug_assertions)]
#[test]
fn escape_closes_the_usage_tab() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    open_usage_view(&app, hwnd, 1);
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    ui_probe::post_key(hwnd, app.pid, common::VK_ESCAPE).unwrap();
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "Esc did not close Agent usage: {title:?}");
    // One tab is left: closing it closes the window.
    app.tab_command(hwnd, CLOSE_TAB);
    assert!(
        app.wait_exit().is_some(),
        "the Agent usage tab is still open"
    );
}

#[cfg(debug_assertions)]
#[test]
fn escape_on_a_lone_view_keeps_the_window() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    open_usage_view(&app, hwnd, 1);
    // Close the terminal tab: Agent usage is the only tab left.
    app.tab_command(hwnd, PREV_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "{title:?}");
    app.tab_command(hwnd, CLOSE_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "Agent usage");
    assert!(title.is_ok(), "{title:?}");
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    ui_probe::post_key(hwnd, app.pid, common::VK_ESCAPE).unwrap();
    thread::sleep(Duration::from_millis(1500));
    assert!(app.is_running(), "Esc on the only tab quit DolfTerm");
    assert_eq!(
        common::tab_title(&ui_probe::window_text(hwnd)),
        "Agent usage"
    );
    // Closing the tab itself still closes the window.
    app.tab_command(hwnd, CLOSE_TAB);
    assert!(
        app.wait_exit().is_some(),
        "closing the only tab left the window open"
    );
}

#[cfg(debug_assertions)]
#[test]
fn usage_range_click_and_wheel_change_the_view() {
    use dolf_ui::views::usage::{
        Range, UsageLayout, UsageSource, UsageViewState, fixture, view_summary,
    };
    let mut app = Dolfterm::launch_with_test_host_and(None, &["--dev-usage-fixture"]);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let before = open_usage_view(&app, hwnd, 1);
    let pane = app.chrome(hwnd, 2, true).pane;
    let st = UsageViewState {
        range: Range::Days7,
        agent: None,
        hover: None,
        pressed: None,
        scroll: 0.0,
        empty: false,
        source: UsageSource::Read(String::new()),
    };
    let lay = UsageLayout::compute(pane, &view_summary(&fixture(), &st), &st);
    let (_, days30) = lay.segments[1];
    // An unfocused click on the segment changes nothing (S20)...
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_click(hwnd, Dolfterm::center_px(hwnd, days30));
    thread::sleep(Duration::from_millis(800));
    let unfocused = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(5))
        .unwrap();
    // (the press shows; only the range text and data would differ, so compare the KPI row)
    assert!(
        !changed_inside(hwnd, &before, &unfocused, lay.kpis[0]),
        "an unfocused click changed the range"
    );
    // ...a focused one shows 30 days.
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, days30));
    let ranged = app
        .wait_capture_other_than(hwnd, &unfocused, Duration::from_secs(5))
        .expect("the range click changed nothing");
    let ranged = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(5))
        .unwrap_or(ranged);
    assert!(changed_inside(hwnd, &before, &ranged, lay.kpis[0]));
    // The wheel over the pane scrolls the view, even in the background: it is exempt from the
    // focus gate (it only moves the scroll offset; Windows 11 scrolls inactive windows).
    // In the background a click on "All" still does nothing (S20)...
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_click(hwnd, Dolfterm::center_px(hwnd, lay.segments[3].1));
    thread::sleep(Duration::from_millis(800));
    let unfocused = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(5))
        .unwrap();
    assert!(
        !changed_inside(hwnd, &ranged, &unfocused, lay.kpis[0]),
        "an unfocused click changed the range"
    );
    // ...but the wheel scrolls.
    app.wheel(hwnd, -120);
    assert!(
        app.wait_capture_change(hwnd, &unfocused, Duration::from_secs(5)),
        "an unfocused wheel did not scroll"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

/// A plain shell, with no agent installed or running, still exposes the plan meters.
#[cfg(debug_assertions)]
#[test]
fn footer_hover_shows_the_agent_chart_without_switching_tabs() {
    const REST_ON_CLAUDE: u32 = 16;
    const REST_ON_CODEX: u32 = 17;
    const LEAVE_LOGOS: u32 = 18;
    let mut app = Dolfterm::launch_with_test_host_and(None, &["--dev-usage-fixture"]);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let parts = app.chrome(hwnd, 1, true).sidebar_parts.unwrap();
    let chart = RectF {
        x: 12.0,
        y: parts.footer_y - 150.0,
        w: 240.0,
        h: 142.0,
    };
    let settle = || {
        app.wait_stable_capture(hwnd, Duration::from_millis(750), Duration::from_secs(7))
            .expect("footer did not settle")
    };
    // The blank frame between two different hover targets can be stable while
    // the deadline is pending. Wait for the requested chart, then assert that
    // it remains visible and differs from the previous agent.
    let wait_for_chart = |previous: &ui_probe::Capture| {
        let deadline = std::time::Instant::now() + Duration::from_secs(7);
        loop {
            let shot = ui_probe::capture_client(hwnd, app.pid).unwrap();
            if (shot.width, shot.height) == (previous.width, previous.height)
                && changed_inside(hwnd, previous, &shot, chart)
                && output_bar_blocks(hwnd, &shot, chart) > 0
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no new chart appeared"
            );
            thread::sleep(Duration::from_millis(50));
        }
        settle()
    };
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    let before = settle();
    assert_eq!(output_bar_blocks(hwnd, &before, chart), 0);
    // Each provider has a progress bar in the account strip even in an empty shell.
    let terminal = app.chrome(hwnd, 1, true).terminal;
    let scale = common::scale(hwnd);
    let y = common::px((terminal.y + terminal.h - 17.0) * scale);
    assert!(terminal.w >= 420.0);
    // Codex is over 90 % in the sample data.
    for (offset, color) in [
        (0.0, theme::DONE_GREEN),
        (terminal.w / 2.0, theme::LIMIT_HIGH),
    ] {
        let start = common::px((terminal.x + offset) * scale);
        let end = common::px((terminal.x + offset + terminal.w / 2.0) * scale);
        let bar = (start..end).filter(|&x| near_color(pixel(&before, (x, y)), color.0));
        assert!(bar.count() > 20, "missing plan strip at {offset}");
    }
    app.tab_command(hwnd, REST_ON_CLAUDE);
    let claude = wait_for_chart(&before);
    assert!(
        output_bar_blocks(hwnd, &claude, chart) > 0,
        "Claude chart missing"
    );
    app.tab_command(hwnd, REST_ON_CODEX);
    let codex = wait_for_chart(&claude);
    assert!(
        output_bar_blocks(hwnd, &codex, chart) > 0,
        "Codex chart missing"
    );
    assert_eq!((claude.width, claude.height), (codex.width, codex.height));
    assert!(changed_inside(hwnd, &claude, &codex, chart));
    app.tab_command(hwnd, LEAVE_LOGOS);
    let gone = settle();
    assert_eq!(output_bar_blocks(hwnd, &gone, chart), 0);
    assert_eq!(common::tab_title(&ui_probe::window_text(hwnd)), "DOLFREADY");
    assert!(!app.host_dir().join("usage.json").exists());
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

#[cfg(debug_assertions)]
#[test]
fn status_line_receives_json_without_opening_a_window_or_logging_the_payload() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let host = tempfile::tempdir().unwrap();
    let mut helper = Command::new(common::exe())
        .args(["--claude-status-line", "--test-host-dir"])
        .arg(host.path())
        .env("TERM_PROGRAM", "DolfTerm")
        .env("DOLFTERM_SESSION", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let now = i64::try_from(now).unwrap();
    let data = serde_json::json!({
        "workspace":{"current_dir":"do not record this"},
        "rate_limits":{"five_hour":{"used_percentage":33.4,"resets_at":now+1800}}
    });
    helper
        .stdin
        .take()
        .unwrap()
        .write_all(data.to_string().as_bytes())
        .unwrap();
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while helper.try_wait().unwrap().is_none() {
        if std::time::Instant::now() >= end {
            let _ = helper.kill();
            let _ = helper.wait();
            panic!("status helper did not finish");
        }
        thread::sleep(Duration::from_millis(20));
    }
    let result = helper.wait_with_output().unwrap();
    assert!(result.status.success());
    assert_eq!(result.stdout, [] as [u8; 0]);
    assert_eq!(result.stderr, [] as [u8; 0]);
    let limits = dolf_usage::claude_status::limits(host.path(), now);
    assert_eq!(limits.len(), 1);
    assert_eq!(limits[0].used_permille, 334);
    assert_eq!(std::fs::read_dir(host.path()).unwrap().count(), 1);
}
