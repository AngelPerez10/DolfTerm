use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use proptest::prelude::*;

use super::*;
use crate::system::{FakeSystem, RealSystem};

/// Test-only wrapper over `CommandLineToArgvW` (the parser real programs use).
fn command_line_to_argv(line: &[u16]) -> Vec<String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::UI::Shell::CommandLineToArgvW;
    assert_eq!(line.last(), Some(&0), "command line must be NUL-terminated");
    let mut count = 0i32;
    // SAFETY: `line` is NUL-terminated (asserted above) and `count` is a valid out pointer.
    let items = unsafe { CommandLineToArgvW(line.as_ptr(), &raw mut count) };
    assert!(!items.is_null());
    let mut out = Vec::new();
    for i in 0..usize::try_from(count).unwrap() {
        // SAFETY: `items` points to `count` valid wide-string pointers until `LocalFree`.
        let p = unsafe { *items.add(i) };
        let mut len = 0;
        // SAFETY: each string is NUL-terminated, so reads stop at the terminator.
        while unsafe { *p.add(len) } != 0 {
            len += 1;
        }
        // SAFETY: `p` is valid for `len` u16 reads (just measured) and not freed yet.
        let units = unsafe { std::slice::from_raw_parts(p, len) };
        out.push(String::from_utf16(units).unwrap());
    }
    // SAFETY: `items` was allocated by CommandLineToArgvW and is freed exactly once, after the last use.
    unsafe { LocalFree(items.cast()) };
    out
}

#[test]
fn is_on_path_finds_cmd_shims() {
    let sys = FakeSystem::default()
        .with_env("PATH", r"C:\npm")
        .with_file(r"C:\npm\codex.cmd");
    assert!(is_on_path(OsStr::new("codex"), &sys));
    assert!(!is_on_path(OsStr::new("claude"), &sys));
    let sys = FakeSystem::default()
        .with_env("PATH", r"C:\a;C:\b")
        .with_file(r"C:\b\gemini.ps1");
    assert!(is_on_path(OsStr::new("gemini"), &sys));
}

#[test]
fn is_on_path_ignores_relative_and_dot_entries() {
    let sys = FakeSystem::default()
        .with_env("PATH", r".;rel;C:\bin")
        .with_file(r".\codex.exe")
        .with_file(r"rel\codex.exe");
    assert!(!is_on_path(OsStr::new("codex"), &sys));
    let sys = sys.with_file(r"C:\bin\codex.exe");
    assert!(is_on_path(OsStr::new("codex"), &sys));
}

#[test]
fn is_on_path_rejects_names_with_separators() {
    let sys = FakeSystem::default()
        .with_env("PATH", r"C:\bin")
        .with_file(r"C:\bin\codex.exe")
        .with_file(r"C:\codex.exe")
        .with_file(r"C:\bin\a\b.exe");
    for name in [r"..\codex", "C:codex", "a/b", ""] {
        assert!(!is_on_path(OsStr::new(name), &sys), "{name}");
    }
    assert!(!is_on_path(OsStr::new("a\0b"), &sys));
}

fn q(s: &str) -> String {
    let mut v = Vec::new();
    quote_arg(OsStr::new(s), &mut v);
    String::from_utf16(&v).unwrap()
}

#[test]
fn quoting_vectors() {
    assert_eq!(q("abc"), "abc");
    assert_eq!(q(""), "\"\"");
    assert_eq!(q("a b"), "\"a b\"");
    assert_eq!(q("a\"b"), "\"a\\\"b\"");
    assert_eq!(q(r"a\b"), r"a\b");
    assert_eq!(q(r#"a\\"b"#), r#""a\\\\\"b""#);
    assert_eq!(q(r"C:\path with space\"), r#""C:\path with space\\""#);
}

proptest! {
    // Round-trip through the real Windows parser: what we quote is what the child receives.
    #[test]
    fn quoting_round_trips_through_command_line_to_argv(args in proptest::collection::vec("[ -~\t\n\r\u{e9}\u{65e5}]{0,12}", 1..5)) {
        let os: Vec<OsString> = args.iter().map(OsString::from).collect();
        let line = build_command_line(Path::new(r"C:\Program Files\x.exe"), &os).unwrap();
        let parsed = command_line_to_argv(&line);
        prop_assert_eq!(&parsed[1..], &args[..]);
        prop_assert_eq!(&parsed[0], r"C:\Program Files\x.exe");
    }
}

#[test]
fn validate_program_vectors() {
    let v = |s: &str| validate_program(Path::new(s));
    assert_eq!(v(r"C:\T\x.exe"), Ok(()));
    assert_eq!(v(r"C:\T\X.EXE"), Ok(()));
    assert_eq!(v(r"C:\T\x.com"), Ok(()));
    assert_eq!(v("x.exe"), Err(CommandError::RelativePath));
    assert_eq!(v(r#"C:\T\a"b.exe"#), Err(CommandError::InvalidProgram));
    assert_eq!(v(r"C:\T\a.bat:x.exe"), Err(CommandError::InvalidProgram));
    assert_eq!(v(r"C:\T\x.exe:stream"), Err(CommandError::InvalidProgram));
    assert_eq!(v(r"C:\T\run.bat."), Err(CommandError::UnsupportedExtension));
    assert_eq!(v(r"C:\T\run.bat "), Err(CommandError::UnsupportedExtension));
    assert_eq!(v(r"C:\T\run.bat"), Err(CommandError::UnsupportedExtension));
}

#[test]
fn build_command_line_rejects_quote_in_program() {
    assert_eq!(
        build_command_line(Path::new(r#"C:\a"b.exe"#), &[]),
        Err(CommandError::InvalidProgram)
    );
}

#[test]
fn program_is_written_verbatim_without_escaping() {
    let line = build_command_line(Path::new(r"C:\dir with space\x.exe"), &[]).unwrap();
    assert_eq!(
        String::from_utf16(&line[..line.len() - 1]).unwrap(),
        r#""C:\dir with space\x.exe""#
    );
}

#[test]
fn resolve_validates_results() {
    let sys = FakeSystem::default().with_file(r"C:\T\a.bat:x.exe");
    assert_eq!(
        resolve_executable(r"C:\T\a.bat:x.exe".as_ref(), &sys),
        Err(CommandError::InvalidProgram)
    );
    // PATH branch: a directory containing `:` (alternate data stream syntax) is refused too.
    let sys = FakeSystem::default()
        .with_env("PATH", r"C:\T:ads")
        .with_file(r"C:\T:ads\x.exe");
    assert_eq!(
        resolve_executable("x".as_ref(), &sys),
        Err(CommandError::InvalidProgram)
    );
}

#[test]
fn interior_nul_is_rejected() {
    assert_eq!(
        build_command_line(Path::new(r"C:\x.exe"), &["a\0b".into()]),
        Err(CommandError::InteriorNul)
    );
}

#[test]
fn resolves_from_path_skipping_relative_and_dot_entries() {
    let sys = FakeSystem::default()
        .with_env("PATH", r".;relative\dir;;C:\Tools")
        .with_file(r".\git.exe")
        .with_file(r"relative\dir\git.exe")
        .with_file(r"C:\Tools\git.exe");
    assert_eq!(
        resolve_executable("git".as_ref(), &sys),
        Ok(PathBuf::from(r"C:\Tools\git.exe"))
    );
}

#[test]
fn prefers_exe_over_com() {
    let sys = FakeSystem::default()
        .with_env("PATH", r"C:\T")
        .with_file(r"C:\T\x.com")
        .with_file(r"C:\T\x.exe");
    assert_eq!(
        resolve_executable("x".as_ref(), &sys),
        Ok(PathBuf::from(r"C:\T\x.exe"))
    );
}

#[test]
fn rejects_relative_paths_with_separators() {
    let sys = FakeSystem::default();
    assert_eq!(
        resolve_executable(r".\x.exe".as_ref(), &sys),
        Err(CommandError::RelativePath)
    );
    assert_eq!(
        resolve_executable("sub/x.exe".as_ref(), &sys),
        Err(CommandError::RelativePath)
    );
    assert_eq!(
        resolve_executable(r"C:x.exe".as_ref(), &sys),
        Err(CommandError::RelativePath)
    );
    assert_eq!(
        resolve_executable(r"\x.exe".as_ref(), &sys),
        Err(CommandError::RelativePath)
    );
}

#[test]
fn rejects_batch_and_script_files() {
    let sys = FakeSystem::default()
        .with_env("PATH", r"C:\T")
        .with_file(r"C:\T\run.bat");
    assert_eq!(
        resolve_executable("run.bat".as_ref(), &sys),
        Err(CommandError::UnsupportedExtension)
    );
    assert_eq!(
        resolve_executable(r"C:\T\run.CMD".as_ref(), &sys),
        Err(CommandError::UnsupportedExtension)
    );
    assert_eq!(
        resolve_executable("x.ps1".as_ref(), &sys),
        Err(CommandError::UnsupportedExtension)
    );
}

#[test]
fn absolute_path_must_exist() {
    let sys = FakeSystem::default().with_file(r"C:\Program Files\Git\bin\bash.exe");
    assert!(resolve_executable(r"C:\Program Files\Git\bin\bash.exe".as_ref(), &sys).is_ok());
    assert_eq!(
        resolve_executable(r"C:\missing.exe".as_ref(), &sys),
        Err(CommandError::NotFound)
    );
}

#[test]
fn absolute_path_without_extension_tries_exe() {
    let sys = FakeSystem::default()
        .with_file(r"C:\T\tool.exe")
        .with_file(r"C:\T\plain");
    assert_eq!(
        resolve_executable(r"C:\T\tool".as_ref(), &sys),
        Ok(PathBuf::from(r"C:\T\tool.exe"))
    );
    assert_eq!(
        resolve_executable(r"C:\T\plain".as_ref(), &sys),
        Err(CommandError::UnsupportedExtension)
    );
}

#[test]
fn real_system_finds_cmd() {
    let p = resolve_executable("cmd".as_ref(), &RealSystem).unwrap();
    assert!(
        p.to_string_lossy()
            .to_lowercase()
            .ends_with(r"system32\cmd.exe")
    );
}
