//! How an agent is started with what the user asks it (security rule S28).
//!
//! The text travels as one argument of an executable, quoted by `build_command_line`: no shell
//! reads it. So a batch file is never run (what `cmd` does with an argument cannot be prevented by
//! quoting), and an agent whose arguments nobody checked is not started from here: the user can
//! always open it from a terminal.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Component, Path, PathBuf};

use dolf_platform::fsutil::read_bounded;
use dolf_platform::{SystemView, absolute_path_dirs, is_on_path, resolve_executable};
use dolf_render::LogoId;
use dolf_session::Program;
use dolf_ui::{AGENTS, Permissions};

/// The agents of this computer, in `AGENTS` order.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct FoundAgents {
    pub(crate) on_path: Vec<LogoId>,
    /// Those that can be started from here.
    pub(crate) startable: Vec<LogoId>,
}

impl FoundAgents {
    /// Looks for them on `PATH` (S18: nothing is run). It reads the disk.
    pub(crate) fn look(system: &dyn SystemView) -> FoundAgents {
        let that = |found: fn(&str, &dyn SystemView) -> bool| {
            let found = AGENTS.iter().filter(|(name, _)| found(name, system));
            found.map(|&(_, logo)| logo).collect()
        };
        FoundAgents {
            on_path: that(|name, system| is_on_path(OsStr::new(name), system)),
            startable: that(can_start),
        }
    }
}

/// An agent to start.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AgentStart {
    /// Its name in `AGENTS`.
    pub(crate) agent: &'static str,
    pub(crate) permissions: Permissions,
    /// What the user asks; empty to just open it. Never logged nor saved.
    pub(crate) prompt: String,
}

impl fmt::Debug for AgentStart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentStart")
            .field("permissions", &self.permissions)
            .field("prompt_len", &self.prompt.len())
            .finish_non_exhaustive()
    }
}

/// An agent whose command line was checked.
struct Cli {
    name: &'static str,
    /// The end of the path of its script, when npm or pnpm installed it: then what is on `PATH`
    /// is a batch file that runs `node` with that script.
    script: Option<&'static str>,
    ask: &'static [&'static str],
    full: &'static [&'static str],
}

/// Checked with Claude Code 2.1.358 and Codex 0.180.0.
const CLIS: [Cli; 2] = [
    Cli {
        name: "claude",
        script: None,
        ask: &["--permission-mode", "manual"],
        full: &["--permission-mode", "bypassPermissions"],
    },
    Cli {
        name: "codex",
        script: Some(r"node_modules\@openai\codex\bin\codex.js"),
        ask: &["--sandbox", "read-only", "--ask-for-approval", "on-request"],
        full: &["--dangerously-bypass-approvals-and-sandbox"],
    },
];

/// Most of a batch file that is read; those of npm and pnpm take one or two KiB.
const MAX_SHIM_BYTES: u64 = 64 * 1024;

/// Whether the agent called `name` can be started from here on this computer.
fn can_start(name: &str, system: &dyn SystemView) -> bool {
    CLIS.iter()
        .find(|cli| cli.name == name)
        .is_some_and(|cli| locate(cli, system).is_some())
}

/// The agent called `name` as it is started from here, without arguments. It reads the disk.
pub(crate) fn installed(name: &str, system: &dyn SystemView) -> Option<Program> {
    let cli = CLIS.iter().find(|cli| cli.name == name)?;
    locate(cli, system)
}

/// The program that starts the agent, and its arguments. `None` if it cannot be started.
pub(crate) fn command(start: &AgentStart, system: &dyn SystemView) -> Option<Program> {
    let cli = CLIS.iter().find(|cli| cli.name == start.agent)?;
    let mut program = locate(cli, system)?;
    let options = match start.permissions {
        Permissions::Ask => cli.ask,
        Permissions::Settings => &[],
        Permissions::Full => cli.full,
    };
    program.args.extend(options.iter().map(OsString::from));
    program.args.extend(prompt_argument(&start.prompt));
    Some(program)
}

/// The argument that says `prompt`; `None` if it says nothing.
///
/// `--yolo` or `update` alone would be an option or an order to the CLI and not something to do.
/// With a space before them they are neither, for any parser, and an agent reads the same.
fn prompt_argument(prompt: &str) -> Option<OsString> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return None;
    }
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let ambiguous = prompt.starts_with('-') || prompt.chars().all(is_word);
    let space = if ambiguous { " " } else { "" };
    Some(format!("{space}{prompt}").into())
}

/// What runs in a terminal when the user writes the name of `cli`: the first one on `PATH`, by
/// folder. `None` if there is none or if it is a script that is not understood: another version,
/// beside it or in a later folder, is not what the user has.
fn locate(cli: &Cli, system: &dyn SystemView) -> Option<Program> {
    absolute_path_dirs(system).into_iter().find_map(|folder| {
        let with = |extension| folder.join(cli.name).with_extension(extension);
        let has = |extension| system.is_file(&with(extension));
        // The order of `cmd`. PowerShell runs a `.ps1` before any other.
        let found = ["com", "exe", "bat", "cmd", "ps1"].into_iter();
        Some(match found.into_iter().find(|&extension| has(extension))? {
            binary @ ("com" | "exe") if !has("ps1") => Some(Program::new(with(binary), Vec::new())),
            // npm writes a `.ps1` beside its `.cmd` that runs the same.
            "cmd" => through_node(cli, &folder, &with("cmd"), system),
            _ => None,
        })
    })?
}

/// `node` with the script that `shim`, the batch file of a package manager in `folder`, runs.
fn through_node(cli: &Cli, folder: &Path, shim: &Path, system: &dyn SystemView) -> Option<Program> {
    let shim = read_bounded(shim, MAX_SHIM_BYTES).ok()??;
    let script = script_of(&shim, folder, cli.script?)?;
    if !system.is_file(&script) {
        return None;
    }
    // As the batch file does: the `node` beside it, else the one on `PATH`.
    let beside = folder.join("node.exe");
    let node = if system.is_file(&beside) {
        beside
    } else {
        resolve_executable(OsStr::new("node.exe"), system).ok()?
    };
    Some(Program::new(node, vec![script.into_os_string()]))
}

/// The script that `shim`, a batch file in `folder`, runs: a quoted path from its own folder
/// that ends in `suffix`.
fn script_of(shim: &str, folder: &Path, suffix: &str) -> Option<PathBuf> {
    // How pnpm and npm say "the folder of this file".
    const OWN_FOLDER: [&str; 2] = [r"%~dp0\", r"%dp0%\"];
    let relative = shim.split('"').find_map(|quoted| {
        let path = OWN_FOLDER.iter().find_map(|p| quoted.strip_prefix(p))?;
        // Whole folder names, and nothing else for `cmd` to replace.
        let before = path.strip_suffix(suffix)?;
        ((before.is_empty() || before.ends_with('\\')) && !path.contains('%')).then_some(path)
    })?;
    let mut script = folder.to_path_buf();
    for part in Path::new(relative).components() {
        match part {
            Component::Normal(name) => script.push(name),
            Component::ParentDir => {
                script.pop();
            }
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir => return None,
        }
    }
    Some(script)
}

#[cfg(test)]
mod tests;
