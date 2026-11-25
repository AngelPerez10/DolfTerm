//! Which shell the terminal launches.
//!
//! Same policy as `dolf-probe` (`discover_shells` + `default_shell` with the configured name).
//! `dolf-probe` keeps its own three-line copy: `dolf-app` is a binary, and turning it into a
//! library only to share this would pull the window and GPU crates into the probe.

use std::ffi::OsString;
use std::path::PathBuf;

use dolf_config::Config;
use dolf_platform::{RealSystem, default_shell, discover_shells};

/// Why no shell could be chosen.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ShellError {
    /// Discovery found no launchable shell on this system.
    #[error("no shell found on this system")]
    NoShell,
}

/// Program and arguments of the shell to launch: `config.default_shell` by name if it is
/// installed, else PowerShell 7, Windows PowerShell or the first shell found.
pub(crate) fn resolve(config: &Config) -> Result<(PathBuf, Vec<OsString>), ShellError> {
    let shells = discover_shells(&RealSystem);
    let profile =
        default_shell(&shells, config.default_shell.as_deref()).ok_or(ShellError::NoShell)?;
    Ok((profile.program.clone(), profile.args.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolf_config::Config;

    #[test]
    fn shell_resolution_follows_config() {
        let config = Config {
            default_shell: Some("Command Prompt".into()),
            ..Config::default()
        };
        let (program, args) = resolve(&config).unwrap();
        assert!(program.is_absolute());
        assert!(
            program
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("cmd.exe")),
            "{program:?}"
        );
        assert_eq!(args, Vec::<OsString>::new());
    }
}
