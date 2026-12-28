//! Starting the app: the window, the worker threads and what the options change.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Instant;

use dolf_config::state::State;
use dolf_config::{ClipboardSetting, Config};
use dolf_render::{FontSpec, RenderError, TextSystem};
use dolf_session::{SessionError, SessionEvent, SessionManager};
use dolf_term::{ClipboardPolicy, GridSize, TerminalConfig};
use dolf_ui::{AGENTS, grid_for, padding_px};
use dolf_window::{Waker, Window, WindowError, WindowOptions};
use tracing::{info, warn};

use super::chrome::Chrome;
use super::deadline::Deadlines;
use super::fields::Fields;
use super::gfx::Gfx;
use super::input::TextGate;
use super::procs::ProcWorker;
use super::shared::{Shared, lock};
use super::tabs::{Tab, Tabs};
use super::tooltip::Tooltip;
use super::{FALLBACK_GRID, Terminal, project, tabs, usage, views};
use crate::Options;
use crate::agent_cli::FoundAgents;
use crate::host::{Host, RealHost};
use crate::metrics::Recorder;
use crate::shell::ShellError;

/// Window title while the active tab has none; also the suffix of a tab's title.
const TITLE: &str = "DolfTerm";

/// Initial client area (spec: 1280x800 DIP).
const CLIENT_DIP: (u32, u32) = (1280, 800);

/// Why the session could not be started.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StartError {
    #[error(transparent)]
    Shell(#[from] ShellError),
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error("the folder of the agent cannot be used")]
    AgentFolder,
    #[error("the agent is not on this computer any more")]
    NoAgent,
    #[error("there is no thread to start it on")]
    NoThread,
}

/// A failure that ends the app with a message to the user. Every message is content-free (codes
/// and fixed text), so it may also be logged.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Fatal {
    #[error("The window could not be created or run ({0}).")]
    Window(#[from] WindowError),
    #[error("The graphics device could not be initialised ({0}).")]
    Graphics(RenderError),
    #[error("The shell could not be started ({0}).")]
    Start(StartError),
    #[error("A background thread could not be started (Win32 error {0}).")]
    Thread(i32),
}

pub(super) fn thread_error(err: &std::io::Error) -> Fatal {
    Fatal::Thread(err.raw_os_error().unwrap_or(0))
}

/// The grid of the first shell. It needs only the metrics of `DirectWrite`, which are cheap.
fn first_grid(text: &TextSystem, dpi: u32, chrome: &Chrome) -> GridSize {
    let cell = text.cell_metrics(&FontSpec::terminal(dpi)).ok();
    cell.and_then(|cell| grid_for(chrome.terminal_size(), cell, padding_px(dpi)))
        .unwrap_or_else(|| GridSize::new(FALLBACK_GRID.0, FALLBACK_GRID.1))
}

/// Starts the window and runs it until it closes. Returns the failure to report, if any.
pub(crate) fn run(config: &Config, options: &Options, shared: &Arc<Shared>) -> Result<(), Fatal> {
    let window = Window::create(&WindowOptions {
        title: TITLE.to_owned(),
        client_dip: CLIENT_DIP,
        visible: true,
        custom_frame: true,
        icon_resource: Some(1),
        test_commands: test_commands(options),
    })?;
    let waker = window.waker();
    let dpi = window.dpi();
    let client = window.client_size_px();
    let text = TextSystem::new().map_err(Fatal::Graphics)?;
    let mut chrome = Chrome::new();
    chrome.maximized = window.is_maximized();
    window.set_chrome_regions(chrome.relayout(client, dpi, 1, false));
    // The GPU device is slow, and is created while the shell starts.
    let grid = first_grid(&text, dpi, &chrome);

    let (tx, rx) = mpsc::channel();
    spawn_forwarder(shared, rx, &waker)?;
    *lock(&shared.sessions) = Some(SessionManager::new(tx));
    let terminal = terminal_config(config);
    let mut tabs = Tabs::default();
    if let Some(first) = tabs
        .new_tab(grid)
        .and_then(|id| tabs.get(id))
        .and_then(Tab::focused_pane_id)
    {
        let shell = tabs::Start::default();
        tabs::spawn_starter(shared, &waker, config, terminal.clone(), first, grid, shell)?;
    }
    spawn_agent_scan(shared, &waker);
    let (procs, deadlines) = spawn_agent_status(shared, &waker)?;
    #[cfg(debug_assertions)]
    if let Some(after) = options.test_panic_after {
        arm_test_panic(shared, &waker, after)?;
    }

    let (state_path, state) = saved_state(options);

    let gfx = Gfx::new(window.hwnd(), client, &text, dpi).map_err(Fatal::Graphics)?;
    info!(
        cols = grid.cols,
        rows = grid.rows,
        dpi,
        warp = gfx.gpu.is_warp(),
        "window ready"
    );
    let mut app = Terminal {
        shared: Arc::clone(shared),
        waker: waker.clone(),
        text,
        gfx: Some(gfx),
        tabs,
        chrome,
        ime_anchor: None,
        ime_area_due: false,
        host: host(options),
        config: config.clone(),
        session_config: terminal,
        test_commands: test_commands(options),
        spawn_grid: grid,
        client,
        inbox: VecDeque::new(),
        dpi,
        focused: false,
        minimized: false,
        closing: false,
        needs_frame: true,
        recoveries: 0,
        frame_token: false,
        fatal: None,
        metrics: options.metrics_dir.clone().map(Recorder::new),
        last_shell_tab: None,
        state,
        state_path,
        state_tx: None,
        view_keys: views::ViewHeld::default(),
        text_gate: TextGate::default(),
        separator_drag: None,
        fields: Fields::default(),
        search: None,
        search_worker: None,
        tooltip: Tooltip::default(),
        procs,
        deadlines,
        deadline_set: None,
        spinner_at: Instant::now(),
        spinner_frames: 0,
        projects: project::Projects::new(options),
        usage: usage::Reader::new(usage::logs(config, options)),
        #[cfg(debug_assertions)]
        usage_fixture: options.dev_usage_fixture,
        #[cfg(debug_assertions)]
        rows_dir: options.test_host_dir.clone(),
    };
    app.relayout(&window, client);
    // The first frame (the empty grid) is drawn without waiting for the session.
    waker.wake();
    dolf_window::run(&window, &mut app)?;
    app.fatal.map_or(Ok(()), Err)
}

/// What every session's terminal is made with, from the configuration.
fn terminal_config(config: &Config) -> TerminalConfig {
    TerminalConfig {
        scrollback_lines: config.scrollback_lines,
        clipboard: match config.clipboard {
            ClipboardSetting::Disabled => ClipboardPolicy::Disabled,
            ClipboardSetting::CopyOnly => ClipboardPolicy::CopyOnly,
        },
    }
}

/// The clipboard and dialogs: the real ones, or the test host's files with `--test-host-dir`
/// (debug builds only, security rule S10).
pub(super) fn host(options: &Options) -> Box<dyn Host> {
    #[cfg(debug_assertions)]
    if let Some(dir) = &options.test_host_dir {
        return Box::new(crate::host::TestHost::new(dir.clone()));
    }
    let _ = options;
    Box::new(RealHost)
}

/// Where `state.toml` lives: `%LOCALAPPDATA%\DolfTerm\state.toml`, or (debug builds with
/// `--test-host-dir` only) the test host's directory, so tests never touch the user's. A
/// measurement run (`--metrics-dir`, which `dolf-uibench` drives on the release build) has none:
/// it neither reads nor writes `state.toml`, so the bench never touches the user's and its runs
/// do not depend on what an earlier session remembered. Any other debug run given
/// `--test-state-dir` (every end-to-end test launch) keeps it in that directory.
pub(super) fn state_path(options: &Options) -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(dir) = &options.test_host_dir {
        return Some(dir.join("state.toml"));
    }
    if options.metrics_dir.is_some() {
        return None;
    }
    #[cfg(debug_assertions)]
    if let Some(dir) = &options.test_state_dir {
        return Some(dir.join("state.toml"));
    }
    dolf_platform::paths::data_dir().map(|dir| dir.join("state.toml"))
}

/// Where the state is saved (see [`state_path`]) and what it holds.
fn saved_state(options: &Options) -> (Option<PathBuf>, State) {
    let path = state_path(options);
    let state = path.as_deref().map_or_else(State::default, load_state);
    (path, state)
}

/// Loads `state.toml` (S21: bounded, validated); an invalid one is ignored and rewritten on the
/// next save. Nothing of its content is logged.
fn load_state(path: &std::path::Path) -> State {
    let names: Vec<&str> = AGENTS.iter().map(|(name, _)| *name).collect();
    let (state, rewrite) = State::load(path, &names);
    if rewrite {
        info!("state.toml ignored; it is rewritten on the next save");
    }
    state
}

/// Whether the window acts on `"DolfTerm.TestCommand"`: debug builds launched with
/// `--test-host-dir` only (like S10). Release builds never even register the message.
pub(super) fn test_commands(options: &Options) -> bool {
    #[cfg(debug_assertions)]
    return options.test_host_dir.is_some();
    #[cfg(not(debug_assertions))]
    {
        let _ = options;
        false
    }
}

/// The window title for a tab titled `title`.
pub(super) fn window_title(title: &str) -> String {
    if title.is_empty() {
        TITLE.to_owned()
    } else {
        format!("{title} — {TITLE}")
    }
}

/// Moves session events into [`Shared::events`] and wakes the UI. Ends when every sender is gone
/// (all sessions closed); never joined, it holds nothing that needs cleaning up.
fn spawn_forwarder(
    shared: &Arc<Shared>,
    rx: Receiver<SessionEvent>,
    waker: &Waker,
) -> Result<(), Fatal> {
    let shared = Arc::clone(shared);
    let waker = waker.clone();
    thread::Builder::new()
        .name("dolf-events".into())
        .spawn(move || {
            for event in rx {
                lock(&shared.events).push_back(event);
                waker.wake();
            }
        })
        .map_err(|e| thread_error(&e))?;
    Ok(())
}

/// Looks for the agent CLIs on `PATH` on a `dolf-agents` thread (only whether the files exist,
/// S18: nothing is run), hands the list to the UI through [`Shared::agents`] and ends. Only the
/// number found is logged, never names or paths.
///
/// The thread is detached, not kept for [`Shared::shutdown`]: a check on an unreachable network
/// directory of `PATH` can take any time, and the thread holds nothing that needs cleaning up
/// (the `Shared` it writes to outlives it through its own `Arc`). Without it the sidebar just
/// shows no agents.
fn spawn_agent_scan(shared: &Arc<Shared>, waker: &Waker) {
    let scanned = Arc::clone(shared);
    let waker = waker.clone();
    let scan = thread::Builder::new()
        .name("dolf-agents".into())
        .spawn(move || {
            let system = dolf_platform::RealSystem;
            let found = FoundAgents::look(&system);
            info!(found = found.on_path.len(), "agents detected");
            *lock(&scanned.agents) = Some(found);
            waker.wake();
        });
    if let Err(err) = scan {
        warn!(code = err.raw_os_error(), "agent scan not started");
        // Delivered as none found, so neither the UI nor `--metrics-dir`'s `ready` waits.
        *lock(&shared.agents) = Some(FoundAgents::default());
    }
}

/// Starts the two threads of the agent status: the `dolf-procs` worker, whose findings go to
/// [`Shared::procs`], and the `dolf-deadline` thread. Both wake the UI and block when idle.
fn spawn_agent_status(
    shared: &Arc<Shared>,
    waker: &Waker,
) -> Result<(ProcWorker, Deadlines), Fatal> {
    let procs = {
        let shared = Arc::clone(shared);
        let waker = waker.clone();
        ProcWorker::spawn(move |found| {
            lock(&shared.procs).extend(found);
            waker.wake();
        })
        .map_err(|e| thread_error(&e))?
    };
    let waker = waker.clone();
    let deadlines = Deadlines::spawn(move || waker.wake()).map_err(|e| thread_error(&e))?;
    Ok((procs, deadlines))
}

/// `--test-panic-after-ms` (debug builds only): after `after`, the UI thread panics on its next
/// wake, so the test can check that `main` still closes the sessions.
#[cfg(debug_assertions)]
fn arm_test_panic(
    shared: &Arc<Shared>,
    waker: &Waker,
    after: std::time::Duration,
) -> Result<(), Fatal> {
    let shared = Arc::clone(shared);
    let waker = waker.clone();
    thread::Builder::new()
        .name("dolf-test-panic".into())
        .spawn(move || {
            thread::sleep(after);
            shared
                .panic_now
                .store(true, std::sync::atomic::Ordering::SeqCst);
            waker.wake();
        })
        .map_err(|e| thread_error(&e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Options, state_path};
    use std::path::PathBuf;

    #[test]
    fn measurement_runs_have_no_state_file() {
        let user = state_path(&Options::default());
        assert!(user.is_some_and(|p| p.ends_with(r"DolfTerm\state.toml")));
        let metrics = Options {
            metrics_dir: Some(PathBuf::from(r"C:\m")),
            ..Options::default()
        };
        assert_eq!(state_path(&metrics), None);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn the_test_host_keeps_its_state_file_in_measurement_runs() {
        let both = Options {
            metrics_dir: Some(PathBuf::from(r"C:\m")),
            test_host_dir: Some(PathBuf::from(r"C:\h")),
            ..Options::default()
        };
        assert_eq!(state_path(&both), Some(PathBuf::from(r"C:\h\state.toml")));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn tests_never_use_the_users_state_file() {
        let state = Options {
            test_state_dir: Some(PathBuf::from(r"C:\s")),
            ..Options::default()
        };
        assert_eq!(state_path(&state), Some(PathBuf::from(r"C:\s\state.toml")));
        // The test host's folder wins, and a measurement run still has none.
        let host = Options {
            test_host_dir: Some(PathBuf::from(r"C:\h")),
            test_state_dir: Some(PathBuf::from(r"C:\s")),
            ..Options::default()
        };
        assert_eq!(state_path(&host), Some(PathBuf::from(r"C:\h\state.toml")));
        let metrics = Options {
            metrics_dir: Some(PathBuf::from(r"C:\m")),
            test_state_dir: Some(PathBuf::from(r"C:\s")),
            ..Options::default()
        };
        assert_eq!(state_path(&metrics), None);
    }
}
