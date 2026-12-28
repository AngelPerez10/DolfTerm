//! Discovery of the shells `DolfTerm` can launch (cmd, PowerShell, Git Bash, WSL).

mod integration;

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use crate::command::resolve_executable;
use crate::system::{Hive, SystemView};

/// Kind of shell a profile launches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    /// PowerShell 7+ (`pwsh.exe`).
    PowerShell7,
    /// Windows PowerShell 5.1 (`powershell.exe`).
    WindowsPowerShell,
    /// Command Prompt (`cmd.exe`).
    Cmd,
    /// Git for Windows `bash.exe`.
    GitBash,
    /// A WSL distribution launched through `wsl.exe`.
    Wsl,
}

/// A launchable shell: display name, kind, absolute program path and arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellProfile {
    /// Name shown to the user.
    pub name: String,
    /// Kind of shell.
    pub kind: ShellKind,
    /// Absolute path of the executable.
    pub program: PathBuf,
    /// Arguments (unquoted; quoting happens when the command line is built).
    pub args: Vec<OsString>,
    /// Variables it starts with, over the inherited ones.
    pub env: Vec<(OsString, OsString)>,
}

const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

/// Environment variable interpreted as an absolute path; relative values are ignored.
fn abs_env(view: &dyn SystemView, key: &str) -> Option<PathBuf> {
    let path = PathBuf::from(view.env_var(key)?);
    path.is_absolute().then_some(path)
}

/// `Some(path)` only when it is an existing file.
fn existing(view: &dyn SystemView, path: PathBuf) -> Option<PathBuf> {
    (path.is_absolute() && view.is_file(&path)).then_some(path)
}

fn profile(name: &str, kind: ShellKind, program: PathBuf, args: &[&str]) -> ShellProfile {
    ShellProfile {
        name: name.to_owned(),
        kind,
        program,
        args: args.iter().map(OsString::from).collect(),
        env: Vec::new(),
    }
}

fn powershell7(view: &dyn SystemView) -> Option<ShellProfile> {
    let from_pf = abs_env(view, "ProgramFiles")
        .map(|pf| pf.join("PowerShell").join("7").join("pwsh.exe"))
        .and_then(|p| existing(view, p));
    let program = from_pf.or_else(|| resolve_executable(OsStr::new("pwsh"), view).ok())?;
    Some(profile(
        "PowerShell",
        ShellKind::PowerShell7,
        program,
        &["-NoLogo"],
    ))
}

fn windows_powershell(view: &dyn SystemView) -> Option<ShellProfile> {
    let path = abs_env(view, "SystemRoot")?
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    let program = existing(view, path)?;
    Some(profile(
        "Windows PowerShell",
        ShellKind::WindowsPowerShell,
        program,
        &["-NoLogo"],
    ))
}

fn cmd(view: &dyn SystemView) -> Option<ShellProfile> {
    let from_comspec = view
        .env_var("ComSpec")
        .and_then(|c| resolve_executable(&c, view).ok());
    let program = from_comspec.or_else(|| {
        let path = abs_env(view, "SystemRoot")?
            .join("System32")
            .join("cmd.exe");
        existing(view, path)
    })?;
    Some(profile("Command Prompt", ShellKind::Cmd, program, &[]))
}

fn git_bash(view: &dyn SystemView) -> Option<ShellProfile> {
    let from_registry = [Hive::LocalMachine, Hive::CurrentUser]
        .into_iter()
        .filter_map(|hive| view.reg_string(hive, r"SOFTWARE\GitForWindows", "InstallPath"))
        .map(|dir| PathBuf::from(dir).join("bin").join("bash.exe"))
        .find_map(|p| existing(view, p));
    let program = from_registry.or_else(|| {
        let path = abs_env(view, "ProgramFiles")?
            .join("Git")
            .join("bin")
            .join("bash.exe");
        existing(view, path)
    })?;
    Some(profile(
        "Git Bash",
        ShellKind::GitBash,
        program,
        &["--login", "-i"],
    ))
}

fn wsl(view: &dyn SystemView) -> Vec<ShellProfile> {
    let Some(wsl_exe) = abs_env(view, "SystemRoot")
        .map(|r| r.join("System32").join("wsl.exe"))
        .and_then(|p| existing(view, p))
    else {
        return Vec::new();
    };
    let mut names: Vec<String> = view
        .reg_subkeys(Hive::CurrentUser, LXSS)
        .into_iter()
        .filter_map(|guid| {
            let key = format!(r"{LXSS}\{guid}");
            let name = view.reg_string(Hive::CurrentUser, &key, "DistributionName")?;
            (view.reg_dword(Hive::CurrentUser, &key, "State") == Some(1)
                && !name.is_empty()
                && !name.to_lowercase().starts_with("docker-desktop"))
            .then_some(name)
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
        .into_iter()
        .map(|name| ShellProfile {
            name: format!("WSL: {name}"),
            kind: ShellKind::Wsl,
            program: wsl_exe.clone(),
            args: vec![OsString::from("-d"), OsString::from(name)],
            env: Vec::new(),
        })
        .collect()
}

/// Discovers the shells available on the system, in display order: PowerShell 7,
/// Windows PowerShell, Command Prompt, Git Bash, then WSL distributions sorted by name.
pub fn discover_shells(view: &dyn SystemView) -> Vec<ShellProfile> {
    powershell7(view)
        .into_iter()
        .chain(windows_powershell(view))
        .chain(cmd(view))
        .chain(git_bash(view))
        .chain(wsl(view))
        .collect()
}

/// Picks the default shell: `preferred` by case-insensitive name if present, else the first
/// PowerShell 7, else the first Windows PowerShell, else the first profile.
#[must_use]
pub fn default_shell<'a>(
    shells: &'a [ShellProfile],
    preferred: Option<&str>,
) -> Option<&'a ShellProfile> {
    preferred
        .and_then(|want| shells.iter().find(|s| s.name.eq_ignore_ascii_case(want)))
        .or_else(|| shells.iter().find(|s| s.kind == ShellKind::PowerShell7))
        .or_else(|| {
            shells
                .iter()
                .find(|s| s.kind == ShellKind::WindowsPowerShell)
        })
        .or_else(|| shells.first())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{FakeSystem, RealSystem};

    fn base() -> FakeSystem {
        FakeSystem::default()
            .with_env("SystemRoot", r"C:\Windows")
            .with_env("ProgramFiles", r"C:\Program Files")
            .with_env("PATH", r"C:\Windows\System32")
            .with_file(r"C:\Windows\System32\cmd.exe")
            .with_file(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
    }

    #[test]
    fn minimal_system_has_windows_powershell_and_cmd() {
        let names: Vec<_> = discover_shells(&base())
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["Windows PowerShell", "Command Prompt"]);
    }

    #[test]
    fn comspec_relative_path_falls_back_to_system_cmd() {
        let s = discover_shells(&base().with_env("ComSpec", r"evil\cmd.exe"));
        let cmd = s.iter().find(|p| p.kind == ShellKind::Cmd).unwrap();
        assert_eq!(cmd.program, PathBuf::from(r"C:\Windows\System32\cmd.exe"));
    }

    #[test]
    fn absolute_comspec_is_honoured() {
        let sys = base()
            .with_env("ComSpec", r"C:\Tools\cmd.exe")
            .with_file(r"C:\Tools\cmd.exe");
        let s = discover_shells(&sys);
        let cmd = s.iter().find(|p| p.kind == ShellKind::Cmd).unwrap();
        assert_eq!(cmd.program, PathBuf::from(r"C:\Tools\cmd.exe"));
    }

    #[test]
    fn batch_comspec_falls_back_to_system_cmd() {
        let sys = base()
            .with_env("ComSpec", r"C:\Tools\evil.bat")
            .with_file(r"C:\Tools\evil.bat");
        let s = discover_shells(&sys);
        let cmd = s.iter().find(|p| p.kind == ShellKind::Cmd).unwrap();
        assert_eq!(cmd.program, PathBuf::from(r"C:\Windows\System32\cmd.exe"));
    }

    #[test]
    fn git_bash_from_registry_with_login_args() {
        let sys = base()
            .with_reg_string(
                Hive::LocalMachine,
                r"SOFTWARE\GitForWindows",
                "InstallPath",
                r"D:\Git",
            )
            .with_file(r"D:\Git\bin\bash.exe");
        let g = discover_shells(&sys)
            .into_iter()
            .find(|p| p.kind == ShellKind::GitBash)
            .unwrap();
        assert_eq!(g.program, PathBuf::from(r"D:\Git\bin\bash.exe"));
        assert_eq!(g.args, [OsString::from("--login"), OsString::from("-i")]);
    }

    #[test]
    fn wsl_lists_installed_distros_sorted_without_docker() {
        let lxss = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
        let distro = |sys: FakeSystem, guid: &str, name: &str, state: u32| {
            let key = format!(r"{lxss}\{guid}");
            sys.with_subkey(Hive::CurrentUser, lxss, guid)
                .with_reg_string(Hive::CurrentUser, &key, "DistributionName", name)
                .with_reg_dword(Hive::CurrentUser, &key, "State", state)
        };
        let sys = base().with_file(r"C:\Windows\System32\wsl.exe");
        let sys = distro(sys, "{b}", "Ubuntu", 1);
        let sys = distro(sys, "{a}", "Debian", 1);
        let sys = distro(sys, "{c}", "docker-desktop", 1);
        let sys = distro(sys, "{d}", "Broken", 3);
        let sys = distro(sys, "{e}", "", 1);
        let wsl: Vec<_> = discover_shells(&sys)
            .into_iter()
            .filter(|p| p.kind == ShellKind::Wsl)
            .collect();
        assert_eq!(
            wsl.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["WSL: Debian", "WSL: Ubuntu"]
        );
        assert_eq!(
            wsl[0].args,
            [OsString::from("-d"), OsString::from("Debian")]
        );
    }

    #[test]
    fn relative_roots_and_install_path_are_ignored() {
        let sys = FakeSystem::default()
            .with_env("SystemRoot", r"Windows")
            .with_env("ProgramFiles", r"Program Files")
            .with_file(r"Windows\System32\cmd.exe")
            .with_file(r"Program Files\Git\bin\bash.exe")
            .with_reg_string(
                Hive::LocalMachine,
                r"SOFTWARE\GitForWindows",
                "InstallPath",
                r"rel\Git",
            )
            .with_file(r"rel\Git\bin\bash.exe");
        let shells = discover_shells(&sys);
        assert_eq!(shells.len(), 0, "{shells:?}");
    }

    #[test]
    fn pwsh_is_first_and_default() {
        let sys = base().with_file(r"C:\Program Files\PowerShell\7\pwsh.exe");
        let shells = discover_shells(&sys);
        assert_eq!(shells[0].kind, ShellKind::PowerShell7);
        assert_eq!(
            default_shell(&shells, None).unwrap().kind,
            ShellKind::PowerShell7
        );
        assert_eq!(
            default_shell(&shells, Some("command prompt")).unwrap().kind,
            ShellKind::Cmd
        );
        assert_eq!(
            default_shell(&shells, Some("nonexistent")).unwrap().kind,
            ShellKind::PowerShell7
        );
    }

    #[test]
    fn real_system_has_cmd_and_windows_powershell() {
        let kinds: Vec<_> = discover_shells(&RealSystem)
            .into_iter()
            .map(|s| s.kind)
            .collect();
        assert!(kinds.contains(&ShellKind::Cmd) && kinds.contains(&ShellKind::WindowsPowerShell));
    }
}
