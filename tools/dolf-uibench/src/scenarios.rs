//! What is measured: first frame, idle, typing, tabs and views.

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use dolf_platform::cycles_per_ms;

use super::app::{App, Target, start};
use super::flood::VK_RETURN;
use super::{SETTLE, mib};
use dolf_uiprobe as ui_probe;

pub(super) const MARK_IDLE_START: usize = 0;
const MARK_IDLE_END: usize = 1;
pub(super) const VK_ESCAPE: u16 = 0x1B;
const IDLE_SETTLE: Duration = Duration::from_secs(5);
const IDLE_WINDOW: Duration = Duration::from_secs(10);
pub(super) const KEY_GAP: Duration = Duration::from_millis(40);
pub(super) const TYPED_KEYS: usize = 200;
const SECOND_TAB_TIMEOUT: Duration = Duration::from_secs(15);

/// How long a view tab may take to show its title.
const VIEW_TIMEOUT: Duration = Duration::from_secs(5);

/// Window titles of the view tabs (the label before the `" — DolfTerm"` suffix).
const NEW_SESSION_TITLE: &str = "New session";
const USAGE_TITLE: &str = "Agent usage";
pub(super) const WM_LBUTTONDOWN: u32 = 0x0201;
pub(super) const WM_LBUTTONUP: u32 = 0x0202;
pub(super) const MK_LBUTTON: usize = 0x0001;

/// `first_frame_ms` of one launch that does nothing but start and close.
pub(super) fn first_frame(exe: &Path, work: &Path, config: &Path, name: &str) -> Result<f64> {
    Ok(start(exe, work, config, name)?.close()?.first_frame_ms)
}

/// Idle scenario: private MiB at the end of the window and CPU ms used during it.
pub(super) fn idle(app: &App, target: Target) -> Result<(f64, f64)> {
    thread::sleep(IDLE_SETTLE);
    target.mark(MARK_IDLE_START)?;
    let before = app.metrics()?;
    thread::sleep(IDLE_WINDOW);
    let after = app.metrics()?;
    target.mark(MARK_IDLE_END)?;
    let used = after.cpu_cycles.saturating_sub(before.cpu_cycles);
    #[allow(clippy::cast_precision_loss)] // far below 2^52
    let cpu_ms = used as f64 / cycles_per_ms().context("cannot read the processor's rate")?;
    Ok((mib(after.private_bytes), cpu_ms))
}

/// Number of `cmd.exe` children of the app.
fn cmd_children(pid: u32) -> Result<usize> {
    Ok(ui_probe::child_processes(pid)?
        .iter()
        .filter(|c| c.exe.eq_ignore_ascii_case("cmd.exe"))
        .count())
}

/// The chrome buttons the bench clicks.
#[derive(Debug, Clone, Copy)]
enum Button {
    /// `+`, which opens New session (spec E9).
    NewTab,
    /// The Agent usage icon, the first of the title bar's right icons.
    Usage,
}

/// The centre, in client pixels, of `button` with `tabs` tabs and the sidebar open.
fn chrome_centre(target: Target, tabs: usize, button: Button) -> Result<(i32, i32)> {
    let dpi = ui_probe::window_dpi(target.hwnd);
    #[allow(clippy::cast_precision_loss)] // window sizes far below 2^24
    let scale = dpi as f32 / 96.0;
    let (w, h) = ui_probe::client_size(target.hwnd, target.pid)?;
    #[allow(clippy::cast_precision_loss)]
    let client_dip = (w as f32 / scale, h as f32 / scale);
    let layout = dolf_ui::chrome::ChromeLayout::compute(client_dip, tabs, true);
    let r = match button {
        Button::NewTab => layout.new_tab,
        Button::Usage => layout.right_icons[0],
    };
    #[allow(clippy::cast_possible_truncation)] // pixel coordinates
    let px = |v: f32| (v * scale).round() as i32;
    Ok((px(r.x + r.w / 2.0), px(r.y + r.h / 2.0)))
}

/// Waits up to [`VIEW_TIMEOUT`] for the window title to start with `label`.
fn wait_title(target: Target, label: &str) -> Result<()> {
    let deadline = Instant::now() + VIEW_TIMEOUT;
    while !ui_probe::window_text(target.hwnd).starts_with(label) {
        ensure!(
            Instant::now() < deadline,
            "the {label} view did not open within {VIEW_TIMEOUT:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Private MiB added by a second terminal tab, and then by the Agent usage view. The second tab
/// is opened as a user does since spec E9: a click on `+` opens New session, and Enter there is
/// Open terminal. It waits for the shell and then a fixed [`IDLE_SETTLE`] (it does not check
/// that the app is idle), and subtracts the private MiB with one tab. Run on a quiet app.
pub(super) fn second_tab(app: &App, target: Target) -> Result<(f64, f64)> {
    thread::sleep(SETTLE);
    let one = app.private_mib()?;
    let before = cmd_children(app.pid)?;
    target.chrome_click(chrome_centre(target, 1, Button::NewTab)?)?;
    wait_title(target, NEW_SESSION_TITLE)?;
    // Enter acts only with the focus (S20), as a real key does.
    ui_probe::post_focus(target.hwnd, target.pid)?;
    target.key(VK_RETURN)?;
    let deadline = Instant::now() + SECOND_TAB_TIMEOUT;
    while cmd_children(app.pid)? <= before {
        ensure!(
            Instant::now() < deadline,
            "the second tab's shell did not start within {SECOND_TAB_TIMEOUT:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
    // Let the shell's first output arrive and the frames settle.
    thread::sleep(IDLE_SETTLE);
    let two = app.private_mib()?;
    target.chrome_click(chrome_centre(target, 2, Button::Usage)?)?;
    wait_title(target, USAGE_TITLE)?;
    thread::sleep(SETTLE);
    let usage = app.private_mib()?;
    eprintln!(
        "dolf-uibench: one tab {one:.1} MiB, two tabs {two:.1} MiB, with Agent usage {usage:.1} MiB"
    );
    Ok((two - one, usage - two))
}

pub(super) fn typing(target: Target) -> Result<()> {
    for _ in 0..TYPED_KEYS {
        target.char('x')?;
        thread::sleep(KEY_GAP);
    }
    target.key(VK_ESCAPE)?;
    thread::sleep(SETTLE);
    Ok(())
}
