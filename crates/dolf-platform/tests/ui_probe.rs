//! `ui_probe` refuses to post to windows the caller does not name as their owner, and its process
//! helpers see real child processes.
#![cfg(feature = "ui-probe")]

use std::process::{Command, Stdio};
use std::time::Duration;

use dolf_platform::{PlatformError, ui_probe};

#[test]
fn posts_to_a_foreign_window_are_refused() {
    let desktop = ui_probe::desktop_window();
    assert_ne!(desktop, 0);
    let me = std::process::id();
    assert!(matches!(
        ui_probe::post_char(desktop, me, 'x'),
        Err(PlatformError::WindowNotOwned { .. })
    ));
    assert!(ui_probe::post_key(desktop, me, 0x0D).is_err());
    assert!(ui_probe::post_close(desktop, me).is_err());
    assert!(ui_probe::post_syscommand(desktop, me, 0xF020).is_err());
    assert!(ui_probe::post_registered(desktop, me, "DolfTerm.MetricsMark", 0).is_err());
    assert!(ui_probe::capture_client(desktop, me).is_err());
    // A handle that is not a window at all.
    assert!(ui_probe::post_char(0, me, 'x').is_err());
    assert!(ui_probe::post_char(0x1234_5670, me, 'x').is_err());
}

#[test]
fn a_process_without_windows_has_none() {
    assert_eq!(
        ui_probe::find_window_of_process(std::process::id(), Duration::from_millis(50)),
        None
    );
}

#[test]
fn child_processes_are_listed_and_watched() {
    let system = std::env::var_os("SystemRoot").unwrap();
    let ping = std::path::Path::new(&system).join(r"System32\PING.EXE");
    let mut child = Command::new(ping)
        .args(["-n", "30", "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let children = ui_probe::child_processes(std::process::id()).unwrap();
    assert!(
        children
            .iter()
            .any(|c| c.pid == child.id() && c.exe.eq_ignore_ascii_case("PING.EXE")),
        "{children:?}"
    );
    let watched = ui_probe::WatchedProcess::open(child.id()).unwrap();
    assert!(!watched.wait_exit(Duration::from_millis(50)));
    child.kill().unwrap();
    assert!(watched.wait_exit(Duration::from_secs(5)));
    let _ = child.wait();
}

#[test]
fn mitigations_of_this_process_can_be_read() {
    let m = ui_probe::process_mitigations(std::process::id()).unwrap();
    // This test binary never hardens itself.
    assert!(!m.strict_handle_checks, "{m:?}");
}
