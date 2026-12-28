#![allow(clippy::unwrap_used)]

use super::app::Target;
use super::scenarios::{MARK_IDLE_START, VK_ESCAPE};
use super::stats::p95;
use super::*;

#[test]
fn p95_of_known_samples() {
    let samples: Vec<f64> = (1..=100).rev().map(f64::from).collect();
    assert_eq!(p95(&samples), Some(95.0));
    assert_eq!(p95(&[7.0]), Some(7.0));
    // Nearest rank: ceil(0.95 * 20) = 19th of 20.
    let twenty: Vec<f64> = (1..=20).map(f64::from).collect();
    assert_eq!(p95(&twenty), Some(19.0));
    assert_eq!(p95(&[]), None);
}

#[test]
fn key_summary_slices_by_ordinal_and_counts_missing() {
    // Two typing keys (one missing), then a command-line key.
    let (p95, missing) = key_summary(&[Some(1.0), None, Some(3.0), Some(100.0)], 3, 4).unwrap();
    assert_eq!(p95, 3.0);
    assert_eq!(missing, 1);
    let (_, none) = key_summary(&[Some(1.0), Some(2.0)], 2, 2).unwrap();
    assert_eq!(none, 0);
    // A key the app never recorded at all is an error, not a shifted slice.
    assert!(key_summary(&[Some(1.0)], 1, 2).is_err());
    // Every typing key missing: no p95.
    assert!(key_summary(&[None, None], 2, 2).is_err());
}

#[test]
fn probe_latencies_pair_by_value() {
    // 10 000 ticks per second: 1 tick = 0.1 ms.
    let posted = [(2, 1_000), (3, 2_000), (4, 3_000)];
    let delivered = [(3, 2_500), (2, 1_100), (2, 9_000)];
    let (ms, missing) = probe_latencies(&posted, &delivered, 10_000);
    assert_eq!(ms.len(), 2);
    assert!(
        (ms[0] - 10.0).abs() < 1e-9 && (ms[1] - 50.0).abs() < 1e-9,
        "{ms:?}"
    );
    assert_eq!(missing, 1);
}

#[test]
fn median_of_known_samples() {
    assert_eq!(median(&[300.0, 120.0, 130.0]), Some(130.0));
    assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
    assert_eq!(median(&[7.0]), Some(7.0));
    assert_eq!(median(&[]), None);
}

#[test]
fn one_flood_saturates_the_default_scrollback() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.txt");
    let lines = write_flood_file(&path, FLOOD_BYTES).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().count(), lines);
    assert!(lines >= SCROLLBACK_LINES, "{lines} lines");
}

#[test]
fn refuses_to_post_when_window_not_owned() {
    // The desktop window, named as if this process owned it: every post is refused.
    let foreign = Target {
        hwnd: ui_probe::desktop_window(),
        pid: std::process::id(),
    };
    let refused = |r: Result<()>| {
        r.unwrap_err()
            .downcast_ref::<ui_probe::PlatformError>()
            .is_some_and(|e| matches!(e, ui_probe::PlatformError::WindowNotOwned { .. }))
    };
    assert!(refused(foreign.char('x')));
    assert!(refused(foreign.text("exit\r")));
    assert!(refused(foreign.key(VK_ESCAPE)));
    assert!(refused(foreign.mark(MARK_IDLE_START)));
    assert!(refused(foreign.close()));
}

#[test]
fn flood_paths_are_plain() {
    assert!(is_plain_path(Path::new(
        r"C:\Users\x\AppData\Local\Temp\dolf-uibench-a1B2\flood.txt"
    )));
    for bad in [
        r"C:\Users\John Smith\Temp\flood.txt",
        r"C:\a&b\flood.txt",
        r"C:\a%PATH%\flood.txt",
        r#"C:\a"b\flood.txt"#,
        r"C:\a^b\flood.txt",
    ] {
        assert!(!is_plain_path(Path::new(bad)), "{bad}");
    }
}

#[test]
fn flood_file_has_the_requested_size() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.txt");
    write_flood_file(&path, 10_000).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(bytes.len(), 10_000);
    assert!(bytes.iter().all(u8::is_ascii));
}

#[test]
fn exe_flag_is_parsed() {
    let p = |a: &[&str]| parse_args(a.iter().map(std::ffi::OsString::from));
    assert_eq!(p(&[]).unwrap(), None);
    assert_eq!(
        p(&["--exe", r"C:\x\dolfterm.exe"]).unwrap(),
        Some(PathBuf::from(r"C:\x\dolfterm.exe"))
    );
    assert!(p(&["--exe"]).is_err());
    assert!(p(&["--bogus", "x"]).is_err());
    assert!(p(&["--exe", "a", "b"]).is_err());
}
