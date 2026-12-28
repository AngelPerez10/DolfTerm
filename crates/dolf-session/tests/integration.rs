//! The shell integration with the real shells of this computer: each says its folder and that a
//! command ended, and its prompt is still the user's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::ffi::OsString;
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use dolf_platform::{Hive, RealSystem, ShellKind, ShellProfile, SystemView, discover_shells};
use dolf_session::{Program, Session, SessionId, SessionSpec};
use dolf_term::{GridSize, ShellReport, TerminalConfig};

const LONG: Duration = Duration::from_secs(20);

/// This computer with other values in some variables.
struct With(&'static [(&'static str, &'static str)]);

impl SystemView for With {
    fn env_var(&self, key: &str) -> Option<OsString> {
        let own = self.0.iter().find(|(name, _)| *name == key);
        own.map_or_else(|| RealSystem.env_var(key), |(_, v)| Some(v.into()))
    }
    fn is_file(&self, path: &Path) -> bool {
        RealSystem.is_file(path)
    }
    fn reg_string(&self, hive: Hive, subkey: &str, value: &str) -> Option<String> {
        RealSystem.reg_string(hive, subkey, value)
    }
    fn reg_dword(&self, hive: Hive, subkey: &str, value: &str) -> Option<u32> {
        RealSystem.reg_dword(hive, subkey, value)
    }
    fn reg_subkeys(&self, hive: Hive, subkey: &str) -> Vec<String> {
        RealSystem.reg_subkeys(hive, subkey)
    }
}

fn shell(kind: ShellKind) -> Option<ShellProfile> {
    let found = discover_shells(&RealSystem)
        .into_iter()
        .find(|p| p.kind == kind);
    if found.is_none() {
        eprintln!("SKIP: {kind:?} not found");
    }
    found
}

struct Running(Session);

impl Running {
    fn start(shell: ShellProfile, cwd: &Path) -> Running {
        let (tx, _) = mpsc::channel();
        let spec = SessionSpec {
            program: Program {
                path: shell.program,
                args: shell.args,
                env: shell.env,
            },
            then: None,
            cwd: Some(cwd.to_path_buf()),
            size: GridSize::new(120, 30),
            terminal: TerminalConfig::default(),
        };
        Running(Session::spawn(SessionId(1), spec, tx).expect("the shell starts"))
    }

    fn type_line(&self, line: &str) {
        let bytes = format!("{line}\r").into_bytes();
        self.0.write(bytes).expect("input queued");
    }

    /// The name of the last folder it said.
    fn last_folder(&self) -> Option<String> {
        let folder = self.0.take_shell()?.folder?;
        Some(folder.file_name()?.to_string_lossy().into_owned())
    }

    /// Waits until the shell is at a prompt in the folder called `name`.
    fn wait_folder(&self, name: &str) {
        let deadline = Instant::now() + LONG;
        let mut report = None;
        while Instant::now() < deadline {
            if let Some(later) = self.0.take_shell() {
                ShellReport::merge_into(&mut report, later);
            }
            let there = |r: &ShellReport| {
                let folder = r.folder.as_deref().and_then(Path::file_name);
                r.prompt && folder.is_some_and(|f| f == name)
            };
            if report.as_ref().is_some_and(there) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let folder = report.and_then(|r| r.folder);
        panic!("not in {name}: {folder:?}\n{}", self.screen());
    }

    fn wait_screen(&self, text: &str) {
        let deadline = Instant::now() + LONG;
        while !self.screen().contains(text) {
            assert!(Instant::now() < deadline, "no {text:?}:\n{}", self.screen());
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn screen(&self) -> String {
        self.0.with_terminal(|t| t.screen_text())
    }

    fn end(self) {
        let _ = self.0.close();
    }
}

/// A folder with another inside, whose name every shell must be told with care.
fn folders() -> tempfile::TempDir {
    let dir = tempfile::Builder::new().prefix("start").tempdir().unwrap();
    std::fs::create_dir(dir.path().join(ODD)).unwrap();
    dir
}

const ODD: &str = "año {0} & 100%";

fn name_of(dir: &tempfile::TempDir) -> String {
    let name = dir.path().file_name().expect("it has a name");
    name.to_string_lossy().into_owned()
}

#[test]
fn cmd_reports_and_keeps_its_prompt() {
    let Some(shell) = shell(ShellKind::Cmd) else {
        return;
    };
    let dir = folders();
    let cmd = Running::start(
        shell.integrated(true, &With(&[("PROMPT", "mine$G")])),
        dir.path(),
    );
    cmd.wait_folder(&name_of(&dir));
    cmd.wait_screen("mine>");
    cmd.type_line("cd año*");
    cmd.wait_folder(ODD);
    assert!(!cmd.screen().contains("9;9"), "{}", cmd.screen());
    cmd.end();
}

/// A prompt that says how the last command went and shows variables of the profile, with names
/// that a hook would use.
const PROFILE: &str = "
$ok = 'my'; $folder = 'own'
function prompt {
    $went = if ($global:?) { 'good' } else { \"bad$LASTEXITCODE\" }
    \"$went $ok $folder $($PWD.Drive.Name)>\"
}
";

#[test]
fn powershell_reports_and_keeps_its_prompt() {
    for kind in [ShellKind::WindowsPowerShell, ShellKind::PowerShell7] {
        let Some(mut shell) = shell(kind) else {
            continue;
        };
        // As a profile would leave it, without running the user's.
        shell.args.push("-NoProfile".into());
        let mut shell = shell.integrated(true, &RealSystem);
        let hook = shell.args.pop().expect("the hook");
        let mut script = OsString::from(common::NO_HISTORY);
        script.push(PROFILE);
        script.push(hook);
        shell.args.push(script);

        let dir = folders();
        let powershell = Running::start(shell, dir.path());
        powershell.wait_folder(&name_of(&dir));
        powershell.wait_screen("good my own C>");
        powershell.type_line("cd año*");
        powershell.wait_folder(ODD);
        // The prompt still sees how the last command went, and nothing is left in the errors.
        powershell.type_line("cmd /c exit 7");
        powershell.wait_screen("bad7 my own C>");
        powershell.type_line("'errors: ' + $Error.Count");
        powershell.wait_screen("errors: 0");
        // In a place that is not a folder, the last one stays. The report comes before the text
        // of the prompt.
        powershell.type_line("cd HKCU:\\");
        powershell.wait_screen("HKCU>");
        assert_eq!(powershell.last_folder().as_deref(), Some(ODD));
        powershell.end();
    }
}

#[test]
fn git_bash_reports_and_keeps_its_prompt() {
    let Some(shell) = shell(ShellKind::GitBash) else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join(".bash_profile"), "PS1='mine$?>'\n").unwrap();
    let mut shell = shell.integrated(true, &With(&[("PROMPT_COMMAND", "echo first # own")]));
    shell.env.push(("HOME".into(), home.path().into()));

    let dir = folders();
    let bash = Running::start(shell, dir.path());
    bash.wait_folder(&name_of(&dir));
    bash.wait_screen("mine0>");
    bash.wait_screen("first");
    bash.type_line("cd año*");
    bash.wait_folder(ODD);
    bash.type_line("(exit 7)");
    bash.wait_screen("mine7>");
    bash.end();
}

/// What prints before each command must not end up inside the report.
#[test]
fn git_bash_reports_with_a_trap_and_a_trace() {
    let Some(shell) = shell(ShellKind::GitBash) else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let profile = "PS1='mine$?>'\ntrap 'printf \"\\e]0;%s\\a\" \"$BASH_COMMAND\"' DEBUG\nset -x\n";
    std::fs::write(home.path().join(".bash_profile"), profile).unwrap();
    let mut shell = shell.integrated(true, &With(&[("PROMPT_COMMAND", "")]));
    shell.env.push(("HOME".into(), home.path().into()));

    let dir = folders();
    let bash = Running::start(shell, dir.path());
    bash.wait_folder(&name_of(&dir));
    bash.type_line("cd año*");
    bash.wait_folder(ODD);
    bash.type_line("(exit 7)");
    bash.wait_screen("mine7>");
    // The path in the report is not text on the screen.
    let screen = bash.screen();
    assert!(
        !screen.contains(&*dir.path().to_string_lossy().replace('\\', "/")),
        "{screen}"
    );
    bash.end();
}

/// A transcript has what the user typed and saw, and not the reports.
#[test]
fn powershell_keeps_its_transcripts_clean() {
    let Some(mut shell) = shell(ShellKind::WindowsPowerShell) else {
        return;
    };
    shell.args.push("-NoProfile".into());
    let mut shell = shell.integrated(true, &RealSystem);
    let hook = shell.args.pop().expect("the hook");
    let mut script = OsString::from(common::NO_HISTORY);
    script.push("\n");
    script.push(hook);
    shell.args.push(script);

    // A folder whose name is in no code page.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("日本 Ω")).unwrap();
    let powershell = Running::start(shell, dir.path());
    powershell.wait_folder(&name_of(&dir));
    powershell.type_line("Start-Transcript said.txt | Out-Null; cd *Ω");
    powershell.wait_folder("日本 Ω");
    powershell.type_line("echo hello; Stop-Transcript | Out-Null; echo closed");
    powershell.wait_screen("\nclosed");
    let said = std::fs::read(dir.path().join("said.txt")).unwrap();
    let said = String::from_utf8_lossy(&said);
    assert!(said.contains("日本 Ω> echo hello"), "{said}");
    assert!(!said.contains('\u{1b}'), "{said}");
    powershell.end();
}
