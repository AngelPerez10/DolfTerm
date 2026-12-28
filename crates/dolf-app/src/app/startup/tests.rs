use std::path::PathBuf;

use super::*;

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

#[test]
fn the_window_of_the_user_takes_the_focus() {
    assert_eq!(show(&Options::default()), Show::Active);
}

#[cfg(debug_assertions)]
#[test]
fn the_window_of_a_test_leaves_the_focus_where_it_is() {
    let test = Options {
        test_state_dir: Some(PathBuf::from(r"C:\s")),
        ..Options::default()
    };
    assert_eq!(show(&test), Show::Inactive);
}
