//! A running `DolfTerm`: starting it, its marks and closing it.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use dolf_platform::ProcessMetrics;
use dolf_platform::metrics::process_metrics;

use super::scenarios::{MK_LBUTTON, WM_LBUTTONDOWN, WM_LBUTTONUP};
use super::{mib, wait_file};
use dolf_uiprobe as ui_probe;

const MARK: &str = "DolfTerm.MetricsMark";

const READY_TIMEOUT: Duration = Duration::from_secs(30);

const EXIT_TIMEOUT: Duration = Duration::from_secs(6);

/// The window of the launched app. Every post goes through `dolf-uiprobe`, which refuses (and
/// sends nothing) unless the window belongs to `pid`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Target {
    pub(super) hwnd: isize,
    pub(super) pid: u32,
}

impl Target {
    pub(super) fn char(self, ch: char) -> Result<()> {
        Ok(ui_probe::post_char(self.hwnd, self.pid, ch)?)
    }

    pub(super) fn key(self, vk: u16) -> Result<()> {
        Ok(ui_probe::post_key(self.hwnd, self.pid, vk)?)
    }

    pub(super) fn mark(self, mark: usize) -> Result<()> {
        Ok(ui_probe::post_registered(self.hwnd, self.pid, MARK, mark)?)
    }

    pub(super) fn close(self) -> Result<()> {
        Ok(ui_probe::post_close(self.hwnd, self.pid)?)
    }

    /// A left click at the client pixel `(x, y)` on the chrome, preceded by the `WM_SETFOCUS` a
    /// real activation delivers (the post does not take the system focus).
    pub(super) fn chrome_click(self, (x, y): (i32, i32)) -> Result<()> {
        ui_probe::post_focus(self.hwnd, self.pid)?;
        ui_probe::post_mouse(self.hwnd, self.pid, WM_LBUTTONDOWN, MK_LBUTTON, x, y)?;
        ui_probe::post_mouse(self.hwnd, self.pid, WM_LBUTTONUP, 0, x, y)?;
        Ok(())
    }

    pub(super) fn text(self, text: &str) -> Result<()> {
        text.chars().try_for_each(|ch| self.char(ch))
    }
}

/// The launched `dolfterm.exe`, killed on drop if it is still running.
#[derive(Debug)]
pub(super) struct App {
    child: Child,
    pub(super) pid: u32,
}

impl App {
    pub(super) fn metrics(&self) -> Result<ProcessMetrics> {
        process_metrics(self.pid).context("cannot read the metrics of dolfterm.exe")
    }

    pub(super) fn private_mib(&self) -> Result<f64> {
        Ok(mib(self.metrics()?.private_bytes))
    }

    /// Waits up to `timeout` for the process to end.
    fn wait_exit(&mut self, timeout: Duration) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            if self.child.try_wait()?.is_some() {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// A launched app whose window exists and whose shell output is on screen.
#[derive(Debug)]
pub(super) struct Running {
    pub(super) app: App,
    pub(super) target: Target,
    metrics_dir: PathBuf,
}

impl Running {
    /// Closes the window, waits for the exit and reads `metrics.json`.
    pub(super) fn close(mut self) -> Result<AppMetrics> {
        self.target.close()?;
        ensure!(
            self.app.wait_exit(EXIT_TIMEOUT)?,
            "dolfterm did not exit within {EXIT_TIMEOUT:?} of WM_CLOSE"
        );
        read_metrics(&self.metrics_dir.join("metrics.json"))
    }
}

/// Launches the app with its own `metrics` and `logs` directories under `work/<name>` and waits
/// for `ready`.
pub(super) fn start(exe: &Path, work: &Path, config: &Path, name: &str) -> Result<Running> {
    let run_dir = work.join(name);
    std::fs::create_dir(&run_dir)?;
    let (app, metrics_dir) = launch(exe, work, &run_dir, config)?;
    let hwnd = ui_probe::find_window_of_process(app.pid, READY_TIMEOUT)
        .context("dolfterm showed no window")?;
    let target = Target { hwnd, pid: app.pid };
    ensure!(
        wait_file(&metrics_dir.join("ready"), READY_TIMEOUT),
        "dolfterm did not show the shell's output within {READY_TIMEOUT:?}"
    );
    Ok(Running {
        app,
        target,
        metrics_dir,
    })
}

fn launch(exe: &Path, work: &Path, run_dir: &Path, config: &Path) -> Result<(App, PathBuf)> {
    let metrics_dir = run_dir.join("metrics");
    let logs = run_dir.join("logs");
    std::fs::create_dir(&metrics_dir)?;
    std::fs::create_dir(&logs)?;
    let child = Command::new(exe)
        .arg("--config")
        .arg(config)
        .arg("--metrics-dir")
        .arg(&metrics_dir)
        .arg("--log-dir")
        .arg(&logs)
        .current_dir(work)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("cannot launch {}", exe.display()))?;
    let pid = child.id();
    Ok((App { child, pid }, metrics_dir))
}

/// `metrics.json` of the app.
#[derive(Debug)]
pub(super) struct AppMetrics {
    pub(super) first_frame_ms: f64,
    /// One entry per key sent, in order; `None` for a key not measured.
    pub(super) key_latency_ms: Vec<Option<f64>>,
    pub(super) presents: u64,
    pub(super) idle_presents: u64,
    /// `(marker value, QPC at delivery)` of each probe the app received.
    pub(super) marker_delivered_qpc: Vec<(u32, u64)>,
}

fn read_metrics(path: &Path) -> Result<AppMetrics> {
    let text = std::fs::read_to_string(path).context("dolfterm wrote no metrics.json")?;
    let v: serde_json::Value = serde_json::from_str(&text).context("invalid metrics.json")?;
    let number = |key: &str| v[key].as_f64().with_context(|| format!("no `{key}`"));
    let count = |key: &str| v[key].as_u64().with_context(|| format!("no `{key}`"));
    Ok(AppMetrics {
        first_frame_ms: number("first_frame_ms")?,
        key_latency_ms: v["key_latency_ms"]
            .as_array()
            .context("no `key_latency_ms`")?
            .iter()
            .map(|s| match s {
                serde_json::Value::Null => Ok(None),
                s => s.as_f64().map(Some).context("non-numeric latency"),
            })
            .collect::<Result<_>>()?,
        presents: count("presents")?,
        idle_presents: count("idle_presents")?,
        marker_delivered_qpc: v["marker_delivered_qpc"]
            .as_array()
            .context("no `marker_delivered_qpc`")?
            .iter()
            .map(|pair| {
                let n = pair[0].as_u64().and_then(|n| u32::try_from(n).ok());
                n.zip(pair[1].as_u64()).context("invalid probe delivery")
            })
            .collect::<Result<_>>()?,
    })
}
