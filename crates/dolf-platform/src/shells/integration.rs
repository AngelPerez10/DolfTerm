//! Shell integration: each shell says the folder it is in (`OSC 9;9`) and that the last command
//! ended (`OSC 133;D`) when it shows its prompt, which stays as the user has it.
//!
//! Nothing is written to disk, neither a script nor a file of the user: `cmd` and Bash take the
//! hook from a variable, and PowerShell from its command line, after the user's profile.

use super::{ShellKind, ShellProfile};
use crate::system::SystemView;

/// For `cmd`: `$e` is ESC and `$P` the folder.
const CMD: &str = r"$e]133;D$e\$e]9;9;$P$e\";

/// What `cmd` shows without a `PROMPT`.
const CMD_PROMPT: &str = "$P$G";

/// For the Bash of Git: `pwd -W` gives the Windows path without starting a process. The line
/// feed it adds is not part of an OSC.
///
/// In a function, whose commands neither a `DEBUG` trap nor `set -x` sees: what they print would
/// end up inside the OSC.
const BASH: &str = r"__dolfterm() { local -; { set +x; } 2>/dev/null; printf '\e]133;D\e\\\e]9;9;'; pwd -W 2>/dev/null; printf '\e\\'; }; __dolfterm";

/// For PowerShell, without double quotes: it travels as an argument. The host writes it, and not
/// `Write-Host`, which a transcript records, nor `[Console]`, which loses the characters that are
/// not in its code page. Its variables have names of its own, since the user's `prompt` sees them.
const POWERSHELL: &str = include_str!("integration.ps1");

impl ShellProfile {
    /// This shell with the hook of its kind, or without it (`on`); WSL has none.
    #[must_use]
    pub fn integrated(mut self, on: bool, view: &dyn SystemView) -> ShellProfile {
        match self.kind {
            ShellKind::Cmd => {
                let own = text_of(view, "PROMPT").unwrap_or_else(|| CMD_PROMPT.to_owned());
                let with_hook = on.then(|| format!("{CMD}{own}"));
                self.set("PROMPT", CMD, &own, with_hook);
            }
            ShellKind::GitBash => {
                let own = text_of(view, "PROMPT_COMMAND").unwrap_or_default();
                let with_hook = if !on || own.ends_with('\\') {
                    // That ending would take the line feed below, and the hook with it.
                    None
                } else if own.is_empty() {
                    // Only this shell's: one inside it, with the `.bashrc` that adds a command to
                    // the variable, would run it once more for each level.
                    Some(format!("export -n PROMPT_COMMAND; {BASH}"))
                } else {
                    // A line feed ends the user's command, whatever it is, comments included.
                    Some(format!("{own}\n{BASH}"))
                };
                self.set("PROMPT_COMMAND", BASH, &own, with_hook);
            }
            ShellKind::PowerShell7 | ShellKind::WindowsPowerShell if on => {
                let hook = ["-NoExit", "-Command", POWERSHELL];
                self.args.extend(hook.map(Into::into));
            }
            ShellKind::PowerShell7 | ShellKind::WindowsPowerShell | ShellKind::Wsl => {}
        }
        self
    }

    /// Sets the variable `name`, which is `own` for the user, to `with_hook`. If `own` has the
    /// `hook` already, `DolfTerm` was started from one of its own shells: it is left as it is or,
    /// without `with_hook`, taken out.
    fn set(&mut self, name: &str, hook: &str, own: &str, with_hook: Option<String>) {
        let value = match (own.contains(hook), with_hook) {
            (false, Some(value)) => value,
            (true, None) => own.replace(hook, "").trim_end().to_owned(),
            (true, Some(_)) | (false, None) => return,
        };
        self.env.push((name.into(), value.into()));
    }
}

/// The variable `name`, if it is there and is text.
fn text_of(view: &dyn SystemView, name: &str) -> Option<String> {
    let value = view.env_var(name)?.into_string().ok()?;
    (!value.is_empty()).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::FakeSystem;

    fn shell(kind: ShellKind) -> ShellProfile {
        ShellProfile {
            name: String::new(),
            kind,
            program: r"C:\shell.exe".into(),
            args: vec!["-first".into()],
            env: Vec::new(),
        }
    }

    fn variable(kind: ShellKind, system: &FakeSystem) -> Option<(String, String)> {
        let shell = shell(kind).integrated(true, system);
        assert_eq!(shell.args, ["-first"]);
        let text = |s: &std::ffi::OsString| s.to_str().unwrap().to_owned();
        shell.env.first().map(|(k, v)| (text(k), text(v)))
    }

    #[test]
    fn cmd_keeps_the_prompt_of_the_user() {
        let own = |prompt: &str| FakeSystem::default().with_env("PROMPT", prompt);
        let value = |system: &FakeSystem| variable(ShellKind::Cmd, system).unwrap().1;
        assert_eq!(value(&FakeSystem::default()), format!("{CMD}$P$G"));
        assert_eq!(value(&own("")), format!("{CMD}$P$G"));
        assert_eq!(value(&own("$T $G")), format!("{CMD}$T $G"));
        // Started from one of its own shells: it is there already, once.
        assert_eq!(variable(ShellKind::Cmd, &own(&format!("{CMD}$G"))), None);
    }

    #[test]
    fn bash_keeps_the_command_of_the_user() {
        let own = |command: &str| FakeSystem::default().with_env("PROMPT_COMMAND", command);
        let value = |system: &FakeSystem| variable(ShellKind::GitBash, system).unwrap().1;
        let alone = format!("export -n PROMPT_COMMAND; {BASH}");
        assert_eq!(value(&FakeSystem::default()), alone);
        assert_eq!(value(&own("date # now")), format!("date # now\n{BASH}"));
        assert_eq!(variable(ShellKind::GitBash, &own(BASH)), None);
        // This one would take the line feed, and the hook with it.
        assert_eq!(variable(ShellKind::GitBash, &own("date \\")), None);
    }

    #[test]
    fn turned_off_it_takes_out_the_one_it_inherits() {
        let off = |kind, name, value: &str| {
            let system = FakeSystem::default().with_env(name, value);
            let shell = shell(kind).integrated(false, &system);
            assert_eq!(shell.args, ["-first"]);
            shell
                .env
                .first()
                .map(|(_, v)| v.to_str().unwrap().to_owned())
        };
        let cmd = |value: &str| off(ShellKind::Cmd, "PROMPT", value);
        assert_eq!(cmd("$G"), None);
        assert_eq!(cmd(&format!("{CMD}$G")), Some("$G".to_owned()));
        let bash = |value: &str| off(ShellKind::GitBash, "PROMPT_COMMAND", value);
        assert_eq!(bash("date"), None);
        assert_eq!(bash(&format!("date\n{BASH}")), Some("date".to_owned()));
        assert_eq!(bash(BASH), Some(String::new()));
        assert_eq!(off(ShellKind::WindowsPowerShell, "PROMPT", "x"), None);
    }

    #[test]
    fn powershell_takes_the_hook_after_its_profile() {
        for kind in [ShellKind::PowerShell7, ShellKind::WindowsPowerShell] {
            let shell = shell(kind).integrated(true, &FakeSystem::default());
            assert_eq!(shell.args[..3], ["-first", "-NoExit", "-Command"]);
            assert_eq!(shell.args.len(), 4);
            assert_eq!(shell.env, []);
        }
        assert!(!POWERSHELL.contains('"'));
    }

    #[test]
    fn wsl_is_left_alone() {
        assert_eq!(
            shell(ShellKind::Wsl).integrated(true, &FakeSystem::default()),
            shell(ShellKind::Wsl)
        );
    }
}
