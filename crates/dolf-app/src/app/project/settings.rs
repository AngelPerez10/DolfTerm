//! Which folders may be read, and where the settings of git that are not in a repository are.

use std::path::Path;
#[cfg(debug_assertions)]
use std::path::PathBuf;

use dolf_platform::{RealSystem, paths};
use dolf_project::UserFiles;

use crate::Options;

#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub(super) enum Settings {
    OfUser,
    /// The launch folder of a test, which never reads the user's settings nor leaves it: its shell
    /// may be in the folder of the user, and that one may be a repository.
    #[cfg(debug_assertions)]
    Test(PathBuf),
}

impl Settings {
    /// `None` in a measurement run (`--metrics-dir`), which must not depend on the folder it runs
    /// in: nothing is read then.
    pub(super) fn new(options: &Options) -> Option<Settings> {
        if options.metrics_dir.is_some() {
            return None;
        }
        #[cfg(debug_assertions)]
        if let Some(dir) = options
            .test_host_dir
            .as_ref()
            .or(options.test_state_dir.as_ref())
        {
            return Some(Settings::Test(dir.parent().unwrap_or(dir).to_path_buf()));
        }
        Some(Settings::OfUser)
    }

    pub(super) fn may_read(&self, folder: &Path) -> bool {
        match self {
            Settings::OfUser => folder.is_absolute(),
            #[cfg(debug_assertions)]
            Settings::Test(launch) => folder.starts_with(launch),
        }
    }

    pub(super) fn find(&self) -> UserFiles {
        match self {
            Settings::OfUser => UserFiles::find(&RealSystem, paths::home_dir().as_deref()),
            #[cfg(debug_assertions)]
            Settings::Test(launch) => UserFiles::in_folders(None, Some(&launch.join("home"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_run_of_the_user_reads_what_is_theirs() {
        let user = Settings::new(&Options::default()).unwrap();
        assert_eq!(user, Settings::OfUser);
        assert!(user.may_read(Path::new(r"D:\dev\app")));

        let measured = Options {
            metrics_dir: Some(r"C:\m".into()),
            ..Options::default()
        };
        assert_eq!(Settings::new(&measured), None);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_test_stays_in_its_folder() {
        let host = Options {
            test_host_dir: Some(r"C:\t\launch\host".into()),
            ..Options::default()
        };
        let state = Options {
            test_state_dir: Some(r"C:\t\launch\state".into()),
            ..Options::default()
        };
        for options in [host, state] {
            let test = Settings::new(&options).unwrap();
            assert_eq!(test, Settings::Test(r"C:\t\launch".into()));
            assert!(test.may_read(Path::new(r"C:\t\launch\demo")));
            assert!(!test.may_read(Path::new(r"C:\t")));
            assert!(!test.may_read(Path::new(r"C:\Users\someone")));
            let nowhere = UserFiles::in_folders(None, Some(Path::new(r"C:\t\launch\home")));
            assert_eq!(format!("{:?}", test.find()), format!("{nowhere:?}"));
        }
    }
}
