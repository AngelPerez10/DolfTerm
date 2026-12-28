//! Which shell the terminal launches.
//!
//! Same policy as `dolf-probe` (`discover_shells` + `default_shell` with the configured name).
//! `dolf-probe` keeps its own three-line copy: `dolf-app` is a binary, and turning it into a
//! library only to share this would pull the window and GPU crates into the probe.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use dolf_config::Config;
use dolf_platform::{RealSystem, default_shell, discover_shells, paths};
use dolf_session::Program;

/// Why no shell could be chosen.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ShellError {
    /// Discovery found no launchable shell on this system.
    #[error("no shell found on this system")]
    NoShell,
}

/// The shell to launch: `config.default_shell` by name if it is installed, else PowerShell 7,
/// Windows PowerShell or the first shell found; with its integration unless the user turned it
/// off.
pub(crate) fn resolve(config: &Config) -> Result<Program, ShellError> {
    let shells = discover_shells(&RealSystem);
    let profile = default_shell(&shells, config.default_shell.as_deref())
        .cloned()
        .ok_or(ShellError::NoShell)?
        .integrated(config.shell_integration, &RealSystem);
    Ok(Program {
        path: profile.program,
        args: profile.args,
        env: profile.env,
    })
}

/// `MAX_PATH`: `CreateProcessW` refuses a current directory of `MAX_PATH - 1` UTF-16 units or
/// more (room for the trailing backslash and the NUL), even with the `\\?\` prefix.
const MAX_PATH: usize = 260;

/// Working directory for a new session: `config.starting_directory` if it is an existing
/// directory now that `CreateProcessW` accepts, else the user's profile folder (same rules),
/// else `None` (inherit `DolfTerm`'s).
pub(crate) fn starting_directory(config: &Config) -> Option<PathBuf> {
    choose_cwd(config.starting_directory.as_deref(), paths::home_dir())
}

/// Working directory for a tab opened from New session in `chosen`: `chosen` if it is still an
/// existing directory that `CreateProcessW` accepts (it may have been removed since it was
/// picked), else the fallback of [`starting_directory`].
pub(crate) fn launch_directory(chosen: Option<&Path>, config: &Config) -> Option<PathBuf> {
    if let Some(dir) = chosen {
        if usable(dir) {
            return Some(dir.to_path_buf());
        }
        // The path is user data: only its length is logged (D24).
        tracing::info!(
            path_len = dir.as_os_str().encode_wide().count(),
            "the chosen folder is not usable any more; using the fallback"
        );
    }
    starting_directory(config)
}

/// Whether a program can be started in `p` now. It reads the disk.
pub(crate) fn usable(p: &Path) -> bool {
    fits_create_process(p) && p.is_absolute() && p.is_dir()
}

fn choose_cwd(configured: Option<&Path>, home: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(dir) = configured {
        if usable(dir) {
            return Some(dir.to_path_buf());
        }
        // The path is user data: only its length is logged (D24).
        tracing::warn!(
            path_len = dir.as_os_str().encode_wide().count(),
            "starting_directory is not an existing directory short enough for CreateProcessW; \
             using the profile folder"
        );
    }
    home.filter(|h| usable(h))
}

#[cfg(test)]
mod launch_tests {
    use super::*;

    #[test]
    fn a_vanished_chosen_folder_falls_back_to_the_starting_directory() {
        let dir = tempfile::tempdir().unwrap();
        let start = tempfile::tempdir().unwrap();
        let config = Config {
            starting_directory: Some(start.path().to_path_buf()),
            ..Config::default()
        };
        assert_eq!(
            launch_directory(Some(dir.path()), &config),
            Some(dir.path().to_path_buf())
        );
        let gone = dir.path().join("gone");
        assert_eq!(
            launch_directory(Some(&gone), &config),
            Some(start.path().to_path_buf())
        );
        assert_eq!(
            launch_directory(None, &config),
            Some(start.path().to_path_buf())
        );
    }
}

fn fits_create_process(dir: &Path) -> bool {
    dir.as_os_str().encode_wide().count() < MAX_PATH - 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolf_config::Config;

    #[test]
    fn shell_resolution_follows_config() {
        let config = |shell_integration| Config {
            default_shell: Some("Command Prompt".into()),
            shell_integration,
            ..Config::default()
        };
        let shell = resolve(&config(false)).unwrap();
        assert!(shell.path.is_absolute());
        assert!(
            shell
                .path
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("cmd.exe")),
            "{}",
            shell.path.display()
        );
        assert!(shell.args.is_empty() && shell.env.is_empty());
        let integrated = resolve(&config(true)).unwrap();
        assert_eq!(integrated.path, shell.path);
        assert!(integrated.env.iter().any(|(name, _)| name == "PROMPT"));
        assert!(Config::default().shell_integration);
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
    fn directory_too_long_for_create_process_falls_back_to_home() {
        // CreateProcessW rejects a current directory of MAX_PATH - 1 UTF-16 units or more, even
        // with the \\?\ prefix; such a directory must fall back like a missing one.
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let long = dir
            .path()
            .join("a".repeat(120))
            .join("b".repeat(120))
            .join("c".repeat(40));
        let verbatim = PathBuf::from(format!(r"\\?\{}", long.display()));
        std::fs::create_dir_all(&verbatim).unwrap();
        assert!(long.as_os_str().encode_wide().count() >= 260);
        for configured in [&long, &verbatim] {
            assert!(configured.is_dir(), "{}", configured.display());
            assert_eq!(
                choose_cwd(Some(configured), Some(home.path().to_path_buf())),
                Some(home.path().to_path_buf()),
                "length {}",
                configured.as_os_str().len()
            );
        }
        // The same limit applies to the profile folder.
        assert_eq!(choose_cwd(None, Some(long.clone())), None);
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
