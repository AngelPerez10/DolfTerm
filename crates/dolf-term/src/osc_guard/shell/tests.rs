use std::path::Path;

use super::*;
use crate::osc_guard::OscGuard;

/// What the guard reports after `input`, and what it leaves for the parser.
fn guarded(input: &[u8]) -> (Option<ShellReport>, Vec<u8>) {
    let mut guard = OscGuard::new();
    let mut out = Vec::new();
    // One byte at a time: the sequences may come split anywhere.
    for b in input {
        guard.filter(&[*b], &mut |chunk| out.extend_from_slice(chunk));
    }
    (guard.take_shell(), out)
}

fn folder_of(osc: &str) -> Option<String> {
    let (report, _) = guarded(format!("\x1b]{osc}\x07").as_bytes());
    let folder = report?.folder?;
    Some(folder.to_str().expect("it came from text").to_owned())
}

#[test]
fn a_folder_comes_in_the_forms_shells_use() {
    for (osc, folder) in [
        (r#"9;9;"C:\dev\my app""#, r"C:\dev\my app"),
        (r"9;9;C:\dev", r"C:\dev"),
        (r"9;9;c:/dev//app/", r"C:\dev\app"),
        (r#"9;9;"C:\""#, "C:\\"),
        ("7;file:///C:/dev/my%20app", r"C:\dev\my app"),
        ("7;file://localhost/D:/a%C3%B1o", r"D:\año"),
        ("7;file:///C:/50%25", r"C:\50%"),
        (r"9;9;C:\日本;x", r"C:\日本;x"),
    ] {
        assert_eq!(folder_of(osc).as_deref(), Some(folder), "{osc}");
    }
}

#[test]
fn what_is_not_a_folder_of_this_computer_is_ignored() {
    for osc in [
        "9;9;",
        "9;9",
        "9;9;C:",
        "9;9;C:dev",
        "9;9;dev",
        "9;9;/home/me",
        r"9;9;\\server\share",
        r"9;9;\\?\C:\dev",
        r"9;9;C:\dev\..\..\x",
        r"9;9;C:\dev\.\x",
        r"9;9;C:\dev\...",
        r"9;9;C:\dev\.. ",
        r"9;9;C:\dev \x",
        r"9;9;C:\dev\ ",
        r"9;9;C:\file.txt:stream",
        r"9;9;1:\dev",
        "9;9;ñ:\\dev",
        "9;9;C:\\a\u{202e}b",
        "9;9;C:\\a\u{85}b",
        "7;file://server/C:/dev",
        "7;file://server",
        "7;C:/dev",
        "7;file:///home/me",
        "7;file:///C:/a%2",
        "7;file:///C:/a%zz",
        "7;file:///C:/a%FF",
        "7;file:///C:/a%00b",
        "7;file:///C:/a%0Ab",
        "7;file:///C:/a%2F..%2Fb",
        "7;file:///%5C%5Cserver/share",
    ] {
        assert_eq!(folder_of(osc), None, "{osc}");
    }
    let (report, _) = guarded(b"\x1b]9;9;C:\\a\xffb\x07");
    assert_eq!(report, None);
}

#[test]
fn a_mark_says_the_shell_is_back() {
    let prompt = |osc: &str| guarded(format!("\x1b]{osc}\x1b\\").as_bytes()).0;
    for osc in ["133;A", "133;D", "133;D;1", "133;A;k=i;aid=7"] {
        assert!(prompt(osc).is_some_and(|r| r.prompt), "{osc}");
    }
    for osc in ["133", "133;", "133;B", "133;C", "133;DD", "1337;D", "13;D"] {
        assert_eq!(prompt(osc), None, "{osc}");
    }
}

#[test]
fn reports_are_coalesced_and_the_parser_never_sees_them() {
    let input = b"a\x1b]9;9;C:\\one\x07b\x1b]133;D;0\x1b\\\x1b]7;file:///C:/two\x07\x1b]133;B\x07c";
    let (report, out) = guarded(input);
    let expected = ShellReport {
        folder: Some(PathBuf::from(r"C:\two")),
        prompt: true,
    };
    assert_eq!(report, Some(expected));
    assert_eq!(out, b"a\x1b\\b\x1b\\\x1b\\\x1b\\c");
    // Others go through as they came.
    for other in ["9;hello", "9;99;x", "77;x", "1337;x", "8;;http://x"] {
        let osc = format!("\x1b]{other}\x07");
        assert_eq!(guarded(osc.as_bytes()), (None, osc.clone().into_bytes()));
    }
}

#[test]
fn a_report_must_end_well_and_be_short() {
    // Each family has its limit, for what follows its number and the `;`.
    let of = |head: &str, len: usize| {
        let (report, out) = guarded(format!("\x1b]{head}{}\x07ok", "a".repeat(len)).as_bytes());
        assert_eq!(out, b"\x1b\\ok");
        report.is_some()
    };
    assert!(of(r"9;9;C:\", 4096 - 3) && !of(r"9;9;C:\", 4096 - 2));
    assert!(of("7;file:///C:/", 4096 - 11) && !of("7;file:///C:/", 4096 - 10));
    assert!(of("133;D;", 256 - 2) && !of("133;D;", 256 - 1));
    // CAN aborts it, and so does an ESC that begins something else.
    assert_eq!(guarded(b"\x1b]9;9;C:\\a\x18").0, None);
    assert_eq!(guarded(b"\x1b]9;9;C:\\a\x1b[m").0, None);
    assert_eq!(guarded(b"\x1b]9;9;C:\\a").0, None);
}

#[test]
fn debug_hides_the_folder() {
    let report = ShellReport::folder(Path::new(r"C:\secret").into());
    assert!(!format!("{report:?}").contains("secret"));
}
