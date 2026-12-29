//! Where git keeps the settings that are not in the repository.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use dolf_platform::git::is_on_drive;
use dolf_platform::{Hive, SystemView, links, resolve_executable};

use crate::config::{Config, Source};
use crate::files::read;

/// Longest file of settings or of attributes. Git takes 100 MB of attributes.
pub(crate) const MAX_SETTINGS: u64 = 1024 * 1024;

/// The files with the settings of git that are not in the repository: those of the installation
/// and those of the user.
///
/// They are needed because Git for Windows turns on `core.autocrlf` in the first one: without
/// it, every line of a file with CRLF would look changed.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct UserFiles {
    /// `etc` of the installation.
    system: Option<PathBuf>,
    /// `~/.config/git`.
    xdg: Option<PathBuf>,
    home: Option<PathBuf>,
}

/// Without the paths (D24).
impl std::fmt::Debug for UserFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserFiles")
            .field("system", &self.system.is_some())
            .field("xdg", &self.xdg.is_some())
            .field("home", &self.home.is_some())
            .finish()
    }
}

impl UserFiles {
    /// Those of the user with profile folder `home` in this computer. Nothing is run to find
    /// them; a folder without a drive letter is ignored (a UNC path would reach the network).
    #[must_use]
    pub fn find(view: &dyn SystemView, home: Option<&Path>) -> Self {
        let folder = |v: Option<OsString>| v.map(PathBuf::from).filter(|p| is_on_drive(p));
        // As Git for Windows: `HOME` goes before the profile.
        let home = folder(view.env_var("HOME")).or_else(|| folder(home.map(Into::into)));
        let xdg = folder(view.env_var("XDG_CONFIG_HOME"))
            .or_else(|| home.as_ref().map(|h| h.join(".config")));
        Self {
            system: system_folder(view),
            xdg: xdg.map(|x| x.join("git")),
            home,
        }
    }

    /// Those in the given folders: `etc` of the installation of git and the home of the user.
    #[must_use]
    pub fn in_folders(system: Option<&Path>, home: Option<&Path>) -> Self {
        let folder = |p: Option<&Path>| p.filter(|p| is_on_drive(p)).map(Path::to_path_buf);
        let home = folder(home);
        Self {
            system: folder(system),
            xdg: home.as_ref().map(|h| h.join(".config").join("git")),
            home,
        }
    }

    /// The settings of the user, without those of any repository. With a file that is there but
    /// cannot be read or understood, what depends on it is not known.
    pub(crate) fn config(&self) -> Config {
        let mut config = Config::default();
        let files = [
            self.system.as_ref().map(|s| s.join("gitconfig")),
            self.xdg.as_ref().map(|x| x.join("config")),
            self.home.as_ref().map(|h| h.join(".gitconfig")),
        ];
        for file in files.into_iter().flatten() {
            // The user may keep it elsewhere and have a link here.
            let real = links::resolve(&file).filter(|real| is_on_drive(real));
            let file = real.unwrap_or(file);
            let added = match read(&file, MAX_SETTINGS) {
                Ok(Some(text)) => config.add(&text, Source::User),
                Ok(None) => Ok(()),
                Err(e) => Err(e),
            };
            if added.is_err() {
                config.miss();
            }
        }
        config
    }

    /// The files of attributes for every repository, the one that counts most at the end.
    /// `chosen` is `core.attributesFile`.
    pub(crate) fn attributes(&self, chosen: Option<&str>) -> Vec<PathBuf> {
        let own = match chosen {
            Some(path) => self.chosen(path),
            None => self.xdg.as_ref().map(|x| x.join("attributes")),
        };
        let system = self.system.as_ref().map(|s| s.join("gitattributes"));
        system.into_iter().chain(own).collect()
    }

    /// The file at `path`, that may come from the settings of a repository and say anything: it
    /// has to be on a drive, and without a link on the way but those to the home of the user.
    fn chosen(&self, path: &str) -> Option<PathBuf> {
        let home = self.home.as_deref();
        let path = match path.strip_prefix("~/") {
            Some(rest) => home?.join(rest),
            None => PathBuf::from(path),
        };
        // One that is not absolute would be made so.
        let path = is_on_drive(&path).then(|| std::path::absolute(path).ok())??;
        let known = home.unwrap_or(Path::new(""));
        (is_on_drive(&path) && links::is_free_of_links(&path, known)).then_some(path)
    }
}

/// `etc` of the installation of git: first of the one that a shell would run.
fn system_folder(view: &dyn SystemView) -> Option<PathBuf> {
    let on_path = resolve_executable(OsStr::new("git"), view).ok();
    // `cmd\git.exe` or `mingw64\bin\git.exe`.
    let above = on_path.iter().flat_map(|p| p.ancestors().skip(2).take(2));
    let registered = [Hive::LocalMachine, Hive::CurrentUser]
        .into_iter()
        .filter_map(|hive| view.reg_string(hive, r"SOFTWARE\GitForWindows", "InstallPath"))
        .map(PathBuf::from);
    let usual = view.env_var("ProgramFiles");
    let usual = usual.map(|p| PathBuf::from(p).join("Git"));
    above
        .map(Path::to_path_buf)
        .chain(registered)
        .chain(usual)
        .filter(|p| is_on_drive(p))
        .map(|p| p.join("etc"))
        .find(|p| view.is_file(&p.join("gitconfig")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computer with these variables, this registry and these files.
    #[derive(Default)]
    struct Computer {
        env: Vec<(&'static str, &'static str)>,
        installed: Option<&'static str>,
        files: Vec<&'static str>,
    }

    impl SystemView for Computer {
        fn env_var(&self, key: &str) -> Option<OsString> {
            let found = self.env.iter().find(|(k, _)| k.eq_ignore_ascii_case(key));
            found.map(|(_, v)| v.into())
        }
        fn is_file(&self, path: &Path) -> bool {
            self.files.iter().any(|f| Path::new(f) == path)
        }
        fn reg_string(&self, hive: Hive, _: &str, _: &str) -> Option<String> {
            let installed = self.installed.filter(|_| hive == Hive::LocalMachine);
            installed.map(str::to_owned)
        }
        fn reg_dword(&self, _: Hive, _: &str, _: &str) -> Option<u32> {
            None
        }
        fn reg_subkeys(&self, _: Hive, _: &str) -> Vec<String> {
            Vec::new()
        }
    }

    #[test]
    fn finds_the_installation_that_the_shell_would_run() {
        let mut computer = Computer {
            env: vec![("PATH", r"C:\Portable\cmd"), ("PATHEXT", ".EXE")],
            installed: Some(r"C:\Git"),
            files: vec![r"C:\Git\etc\gitconfig"],
        };
        assert_eq!(system_folder(&computer), Some(r"C:\Git\etc".into()));
        computer.files.push(r"C:\Portable\cmd\git.exe");
        computer.files.push(r"C:\Portable\etc\gitconfig");
        assert_eq!(system_folder(&computer), Some(r"C:\Portable\etc".into()));
        computer = Computer {
            env: vec![("ProgramFiles", r"C:\Programs")],
            installed: Some(r"\\server\git"),
            files: vec![r"\\server\git\etc\gitconfig"],
        };
        assert_eq!(system_folder(&computer), None);
        computer.files.push(r"C:\Programs\Git\etc\gitconfig");
        assert_eq!(
            system_folder(&computer),
            Some(r"C:\Programs\Git\etc".into())
        );
    }

    #[test]
    fn a_folder_of_the_network_is_never_one_of_the_user() {
        let mut computer = Computer::default();
        let files = UserFiles::find(&computer, Some(Path::new(r"C:\Users\a")));
        assert_eq!(files.home, Some(r"C:\Users\a".into()));
        assert_eq!(files.xdg, Some(r"C:\Users\a\.config\git".into()));
        computer.env = vec![("HOME", r"\\server\a"), ("XDG_CONFIG_HOME", r"\\server\b")];
        assert_eq!(
            UserFiles::find(&computer, Some(Path::new(r"C:\Users\a"))),
            files
        );
        computer.env = vec![("HOME", r"D:\a")];
        let moved = UserFiles::find(&computer, Some(Path::new(r"C:\Users\a")));
        assert_eq!(moved.home, Some(r"D:\a".into()));
        assert_eq!(
            UserFiles::find(&Computer::default(), Some(Path::new(r"\\server\a"))),
            UserFiles::default()
        );
        for chosen in [
            r"\\server\x",
            "//server/x",
            r"\\.\pipe\x",
            r"\\.\C:\x",
            "relative",
        ] {
            assert!(files.attributes(Some(chosen)).is_empty(), "{chosen}");
        }
        assert_eq!(files.attributes(Some("~/x")), [Path::new(r"C:\Users\a\x")]);
        assert_eq!(files.attributes(Some("D:/x")), [Path::new("D:/x")]);
    }

    #[test]
    fn debug_says_no_path() {
        let files = UserFiles::in_folders(None, Some(Path::new(r"C:\Users\secret")));
        assert!(!format!("{files:?}").contains("secret"));
    }
}
