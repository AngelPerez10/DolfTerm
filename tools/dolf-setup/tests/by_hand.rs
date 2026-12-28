//! The programs as Windows runs them, in a folder of the test.
#![cfg(debug_assertions)]

use std::fs;
use std::process::Command;

/// Without options, as a double click does.
#[test]
fn the_uninstaller_opened_by_hand_does_not_install() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("programs").join("DolfTerm");
    fs::create_dir_all(&app).unwrap();
    let uninstaller = app.join("uninstall.exe");
    fs::copy(env!("CARGO_BIN_EXE_dolfterm-setup"), &uninstaller).unwrap();
    fs::write(app.join("dolfterm.exe"), []).unwrap();
    let mut command = Command::new(&uninstaller);
    command.args(["--quiet", "--test-places"]).arg(dir.path());
    let ended = command.status().unwrap();
    assert!(ended.success(), "{ended}");
    assert!(!app.exists());
}
