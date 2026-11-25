//! Which shell the terminal launches.
//!
//! Same policy as `dolf-probe` (`discover_shells` + `default_shell` with the configured name).
//! `dolf-probe` keeps its own three-line copy: `dolf-app` is a binary, and turning it into a
//! library only to share this would pull the window and GPU crates into the probe.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use dolf_config::Config;
use dolf_platform::{RealSystem, default_shell, discover_shells, paths};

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

/// Working directory for a new session: `config.starting_directory` if it is an existing
/// directory now, else the user's profile folder, else `None` (inherit `DolfTerm`'s).
pub(crate) fn starting_directory(config: &Config) -> Option<PathBuf> {
    choose_cwd(config.starting_directory.as_deref(), paths::home_dir())
}

fn choose_cwd(configured: Option<&Path>, home: Option<PathBuf>) -> Option<PathBuf> {
    let usable = |p: &Path| p.is_absolute() && p.is_dir();
    if let Some(dir) = configured {
        if usable(dir) {
            return Some(dir.to_path_buf());
        }
        // The path is user data: only its length is logged (D24).
        tracing::warn!(
            path_len = dir.as_os_str().len(),
            "starting_directory is not an existing directory; using the profile folder"
        );
    }
    home.filter(|h| usable(h))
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

#[cfg(test)]
mod cwd_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn configured_directory_is_used_when_it_exists() {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        assert_eq!(
            choose_cwd(Some(dir.path()), Some(home.path().to_path_buf())),
            Some(dir.path().to_path_buf())
        );
    }

    #[test]
    fn missing_or_non_directory_falls_back_to_home() {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let file = dir.path().join("file.txt");
        std::fs::write(&file, "x").unwrap();
        for configured in [Some(dir.path().join("missing")), Some(file), None] {
            assert_eq!(
                choose_cwd(configured.as_deref(), Some(home.path().to_path_buf())),
                Some(home.path().to_path_buf()),
                "{configured:?}"
            );
        }
    }

    #[test]
    fn no_usable_directory_inherits() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        assert_eq!(choose_cwd(Some(&missing), Some(missing.clone())), None);
        assert_eq!(choose_cwd(None, None), None);
        assert_eq!(choose_cwd(Some(Path::new("relative")), None), None);
    }
}
