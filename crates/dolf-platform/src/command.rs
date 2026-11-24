//! Safe executable resolution and Windows command-line construction.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::system::SystemView;

/// Errors raised while resolving an executable or building a command line.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CommandError {
    /// An argument or program path contains a NUL character.
    #[error("command contains an interior NUL character")]
    InteriorNul,
    /// A non-absolute path with directory components (or a drive-relative path) was given.
    #[error("relative executable paths are not allowed")]
    RelativePath,
    /// Only `.exe` and `.com` files may be launched (batch files are refused on purpose).
    #[error("only .exe and .com executables are supported")]
    UnsupportedExtension,
    /// No matching executable was found.
    #[error("executable not found")]
    NotFound,
}

const BACKSLASH: u16 = b'\\' as u16;
const QUOTE: u16 = b'"' as u16;
const SPACE: u16 = b' ' as u16;
const TAB: u16 = b'\t' as u16;

fn push_quoted(arg: &[u16], force: bool, out: &mut Vec<u16>) {
    let needs =
        force || arg.is_empty() || arg.iter().any(|&c| c == QUOTE || c == SPACE || c == TAB);
    if !needs {
        out.extend_from_slice(arg);
        return;
    }
    out.push(QUOTE);
    let mut backslashes = 0usize;
    for &c in arg {
        match c {
            BACKSLASH => backslashes += 1,
            QUOTE => {
                out.extend(std::iter::repeat_n(BACKSLASH, backslashes * 2 + 1));
                out.push(QUOTE);
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n(BACKSLASH, backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n(BACKSLASH, backslashes * 2));
    out.push(QUOTE);
}

/// Appends `arg` to `out` quoted so that `CommandLineToArgvW` / the MSVC runtime parse it back unchanged.
pub fn quote_arg(arg: &OsStr, out: &mut Vec<u16>) {
    let wide: Vec<u16> = arg.encode_wide().collect();
    push_quoted(&wide, false, out);
}

/// Builds a NUL-terminated command line: `argv[0]` is `program` (always quoted), followed by `args`.
///
/// # Errors
/// [`CommandError::InteriorNul`] if the program or any argument contains a NUL character.
pub fn build_command_line(program: &Path, args: &[OsString]) -> Result<Vec<u16>, CommandError> {
    let mut line = Vec::new();
    let prog: Vec<u16> = program.as_os_str().encode_wide().collect();
    if prog.contains(&0) {
        return Err(CommandError::InteriorNul);
    }
    push_quoted(&prog, true, &mut line);
    for arg in args {
        let wide: Vec<u16> = arg.encode_wide().collect();
        if wide.contains(&0) {
            return Err(CommandError::InteriorNul);
        }
        line.push(SPACE);
        push_quoted(&wide, false, &mut line);
    }
    line.push(0);
    Ok(line)
}

fn is_supported_ext(ext: &OsStr) -> bool {
    ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("com")
}

fn with_suffix(name: &OsStr, suffix: &str) -> OsString {
    let mut s = name.to_owned();
    s.push(suffix);
    s
}

/// Resolves `name` to an absolute `.exe`/`.com` path without ever consulting the current directory.
///
/// # Errors
/// [`CommandError::RelativePath`] for non-absolute paths with separators or a drive prefix,
/// [`CommandError::UnsupportedExtension`] for anything but `.exe`/`.com`, [`CommandError::NotFound`]
/// when no candidate exists and [`CommandError::InteriorNul`] for NUL characters.
pub fn resolve_executable(name: &OsStr, view: &dyn SystemView) -> Result<PathBuf, CommandError> {
    let wide: Vec<u16> = name.encode_wide().collect();
    if wide.contains(&0) {
        return Err(CommandError::InteriorNul);
    }
    let path = Path::new(name);
    if path.is_absolute() {
        return resolve_absolute(path, view);
    }
    // `\x`, `C:x`, `.\x`, `sub/x`: anything that is not a bare file name is refused.
    if wide
        .iter()
        .any(|&c| c == BACKSLASH || c == u16::from(b'/') || c == u16::from(b':'))
    {
        return Err(CommandError::RelativePath);
    }
    // The extension (if any) must be supported before any lookup happens.
    let candidates: Vec<OsString> = match path.extension() {
        Some(ext) if is_supported_ext(ext) => vec![name.to_owned()],
        Some(_) => return Err(CommandError::UnsupportedExtension),
        None => vec![with_suffix(name, ".exe"), with_suffix(name, ".com")],
    };
    let path_var = view.env_var("PATH").ok_or(CommandError::NotFound)?;
    for dir in std::env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() || dir.as_os_str() == "." || !dir.is_absolute() {
            continue;
        }
        for cand in &candidates {
            let full = dir.join(cand);
            if view.is_file(&full) {
                return Ok(full);
            }
        }
    }
    Err(CommandError::NotFound)
}

fn resolve_absolute(path: &Path, view: &dyn SystemView) -> Result<PathBuf, CommandError> {
    match path.extension() {
        Some(ext) if is_supported_ext(ext) => {
            if view.is_file(path) {
                Ok(path.to_owned())
            } else {
                Err(CommandError::NotFound)
            }
        }
        Some(_) => Err(CommandError::UnsupportedExtension),
        None => {
            // As given first; an extensionless file is then refused by the extension rule.
            if view.is_file(path) {
                return Err(CommandError::UnsupportedExtension);
            }
            let exe = PathBuf::from(with_suffix(path.as_os_str(), ".exe"));
            if view.is_file(&exe) {
                Ok(exe)
            } else {
                Err(CommandError::NotFound)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::{OsStr, OsString};
    use std::path::{Path, PathBuf};

    use proptest::prelude::*;

    use super::*;
    use crate::system::{FakeSystem, RealSystem};

    /// Test-only wrapper over `CommandLineToArgvW` (the parser real programs use).
    fn command_line_to_argv(line: &[u16]) -> Vec<String> {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::UI::Shell::CommandLineToArgvW;
        let mut count = 0i32;
        // SAFETY: `line` is NUL-terminated (build_command_line guarantees it) and `count` is a valid out pointer.
        let items = unsafe { CommandLineToArgvW(line.as_ptr(), &raw mut count) };
        assert!(!items.is_null());
        let mut out = Vec::new();
        for i in 0..usize::try_from(count).unwrap() {
            // SAFETY: `items` points to `count` valid, NUL-terminated wide-string pointers until `LocalFree`.
            let s = unsafe {
                let p = *items.add(i);
                let mut len = 0;
                while *p.add(len) != 0 {
                    len += 1;
                }
                String::from_utf16(std::slice::from_raw_parts(p, len)).unwrap()
            };
            out.push(s);
        }
        // SAFETY: `items` was allocated by CommandLineToArgvW and is freed exactly once, after the last use.
        unsafe { LocalFree(items.cast()) };
        out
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
        fn quoting_round_trips_through_command_line_to_argv(args in proptest::collection::vec("[ -~\t]{0,12}", 1..5)) {
            let os: Vec<OsString> = args.iter().map(OsString::from).collect();
            let line = build_command_line(Path::new(r"C:\Program Files\x.exe"), &os).unwrap();
            let parsed = command_line_to_argv(&line);
            prop_assert_eq!(&parsed[1..], &args[..]);
            prop_assert_eq!(&parsed[0], r"C:\Program Files\x.exe");
        }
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
}
