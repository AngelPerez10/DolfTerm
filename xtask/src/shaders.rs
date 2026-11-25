//! `cargo xtask shaders [--check]`: compiles the HLSL of `dolf-render` with the Windows SDK
//! `fxc.exe` into the versioned `.cso` files, or checks that they are up to date.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use winreg::RegKey;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY};

/// Environment variable that overrides the `fxc.exe` lookup.
pub(crate) const FXC_ENV: &str = "DOLF_FXC";

const NOT_FOUND: &str = "Windows SDK fxc.exe not found; set DOLF_FXC";

/// One fxc invocation: (output file, profile, entry point).
const OUTPUTS: &[(&str, &str, &str)] = &[
    ("grid_vs.cso", "vs_5_0", "vs_main"),
    ("grid_ps.cso", "ps_5_0", "ps_main"),
];

const SOURCE: &str = "grid.hlsl";

/// Compiles `crates/dolf-render/shaders/grid.hlsl` into the versioned `.cso` files. With
/// `check`, compiles into a temporary directory instead and fails if the versioned files are
/// missing or differ.
pub(crate) fn compile(check: bool) -> anyhow::Result<()> {
    let fxc = find_fxc()?;
    let shader_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("xtask has no parent directory")?
        .join("crates/dolf-render/shaders");
    let source = shader_dir.join(SOURCE);
    if check {
        let fresh = tempfile::tempdir().context("cannot create a temporary directory")?;
        compile_into(&fxc, &source, fresh.path())?;
        let stale = stale_outputs(&shader_dir, fresh.path())?;
        if !stale.is_empty() {
            bail!(stale_message(&stale));
        }
        println!("shaders up to date");
    } else {
        compile_into(&fxc, &source, &shader_dir)?;
        println!("shaders compiled");
    }
    Ok(())
}

fn compile_into(fxc: &Path, source: &Path, out_dir: &Path) -> anyhow::Result<()> {
    for (name, profile, entry) in OUTPUTS {
        let output = Command::new(fxc)
            .args(["/nologo", "/WX", "/T", profile, "/E", entry])
            .args(["/O3", "/Qstrip_debug", "/Qstrip_reflect", "/Fo"])
            .arg(out_dir.join(name))
            .arg(source)
            .output()
            .context("failed to launch fxc.exe")?;
        if !output.status.success() {
            eprint!("{}", String::from_utf8_lossy(&output.stderr));
            bail!(
                "fxc failed for {name} ({profile}, {entry}) with {}",
                output.status
            );
        }
    }
    Ok(())
}

/// Locates `fxc.exe`: `DOLF_FXC` if set, else the newest Windows 10/11 SDK.
pub(crate) fn find_fxc() -> anyhow::Result<PathBuf> {
    find_fxc_from(std::env::var_os(FXC_ENV), kits_root)
}

/// `find_fxc` with its inputs injected: the value of `DOLF_FXC` (tests cannot set environment
/// variables without `unsafe`, which xtask forbids) and the SDK root lookup.
fn find_fxc_from(
    override_path: Option<OsString>,
    kits_root: impl FnOnce() -> Option<PathBuf>,
) -> anyhow::Result<PathBuf> {
    if let Some(path) = override_path {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
        bail!("{NOT_FOUND} (DOLF_FXC does not name an existing file)");
    }
    kits_root()
        .and_then(|root| newest_fxc(&root))
        .context(NOT_FOUND)
}

/// `KitsRoot10` from `HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots` (64-bit view, then
/// the 32-bit one).
fn kits_root() -> Option<PathBuf> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    [KEY_READ, KEY_READ | KEY_WOW64_32KEY]
        .into_iter()
        .find_map(|flags| {
            hklm.open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows Kits\Installed Roots", flags)
                .and_then(|key| key.get_value::<String, _>("KitsRoot10"))
                .ok()
        })
        .map(PathBuf::from)
}

/// `<root>\bin\<highest version>\x64\fxc.exe`, among the version directories that contain it.
fn newest_fxc(kits_root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(kits_root.join("bin"))
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let version = parse_version(entry.file_name().to_str()?)?;
            let fxc = entry.path().join(r"x64\fxc.exe");
            fxc.is_file().then_some((version, fxc))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, fxc)| fxc)
}

/// `"10.0.22621.0"` -> `[10, 0, 22621, 0]`; anything that is not dotted numbers -> `None`.
fn parse_version(name: &str) -> Option<Vec<u32>> {
    let parts = name
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<Vec<u32>>>()?;
    (parts.len() >= 2).then_some(parts)
}

/// Error text of a failed `--check`.
fn stale_message(stale: &[&str]) -> String {
    format!(
        "shaders are out of date ({}); run `cargo xtask shaders` and commit the result.          If grid.hlsl did not change, a different Windows SDK fxc.exe version may be producing          different bytes; point {FXC_ENV} at the fxc.exe the .cso files were built with",
        stale.join(", ")
    )
}

/// Names of the outputs in `shader_dir` that are missing or differ from the ones in `fresh_dir`.
fn stale_outputs(shader_dir: &Path, fresh_dir: &Path) -> anyhow::Result<Vec<&'static str>> {
    let mut stale = Vec::new();
    for (name, _, _) in OUTPUTS {
        let fresh = std::fs::read(fresh_dir.join(name))
            .with_context(|| format!("fxc produced no {name}"))?;
        if std::fs::read(shader_dir.join(name)).ok().as_deref() != Some(fresh.as_slice()) {
            stale.push(*name);
        }
    }
    Ok(stale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }

    #[test]
    fn locates_fxc_from_override() {
        let dir = tempfile::tempdir().unwrap();
        let fxc = dir.path().join("fxc.exe");
        touch(&fxc);
        let found = find_fxc_from(Some(fxc.clone().into_os_string()), || None).unwrap();
        assert_eq!(found, fxc);
    }

    #[test]
    fn missing_fxc_is_a_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope").join("fxc.exe");
        let err = find_fxc_from(Some(missing.into_os_string()), || None).unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("fxc.exe not found"), "{text}");
        assert!(text.contains(FXC_ENV), "{text}");
    }

    #[test]
    fn override_wins_over_the_sdk() {
        let dir = tempfile::tempdir().unwrap();
        let fxc = dir.path().join("custom").join("fxc.exe");
        touch(&fxc);
        let sdk = dir.path().join("kits");
        touch(&sdk.join(r"bin\10.0.26100.0\x64\fxc.exe"));
        let found = find_fxc_from(Some(fxc.clone().into_os_string()), || Some(sdk)).unwrap();
        assert_eq!(found, fxc);
    }

    #[test]
    fn missing_sdk_is_a_clear_error() {
        let err = find_fxc_from(None, || None).unwrap_err();
        assert!(format!("{err:#}").contains("fxc.exe not found"));
        let empty = tempfile::tempdir().unwrap();
        let root = empty.path().to_path_buf();
        let err = find_fxc_from(None, || Some(root)).unwrap_err();
        assert!(format!("{err:#}").contains("fxc.exe not found"));
    }

    #[test]
    fn picks_the_highest_sdk_version_that_has_fxc() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(&root.join(r"bin\10.0.9000.0\x64\fxc.exe"));
        touch(&root.join(r"bin\10.0.22621.0\x64\fxc.exe"));
        // Numerically higher but without x64\fxc.exe: skipped.
        std::fs::create_dir_all(root.join(r"bin\10.0.26100.0\x86")).unwrap();
        // Not a version: ignored.
        touch(&root.join(r"bin\x64\fxc.exe"));
        assert_eq!(
            newest_fxc(root),
            Some(root.join(r"bin\10.0.22621.0\x64\fxc.exe"))
        );
        let found = find_fxc_from(None, || Some(root.to_path_buf())).unwrap();
        assert_eq!(found, root.join(r"bin\10.0.22621.0\x64\fxc.exe"));
    }

    #[test]
    fn stale_message_names_files_and_hints_at_the_sdk() {
        let text = stale_message(&["grid_ps.cso"]);
        assert!(text.contains("grid_ps.cso"), "{text}");
        assert!(text.contains("cargo xtask shaders"), "{text}");
        assert!(text.contains("Windows SDK"), "{text}");
        assert!(text.contains(FXC_ENV), "{text}");
    }

    #[test]
    fn stale_outputs_reports_missing_and_different_files() {
        let committed = tempfile::tempdir().unwrap();
        let fresh = tempfile::tempdir().unwrap();
        for (name, _, _) in OUTPUTS {
            std::fs::write(fresh.path().join(name), b"new").unwrap();
        }
        assert_eq!(
            stale_outputs(committed.path(), fresh.path()).unwrap(),
            vec!["grid_vs.cso", "grid_ps.cso"]
        );
        std::fs::write(committed.path().join("grid_vs.cso"), b"new").unwrap();
        std::fs::write(committed.path().join("grid_ps.cso"), b"old").unwrap();
        assert_eq!(
            stale_outputs(committed.path(), fresh.path()).unwrap(),
            vec!["grid_ps.cso"]
        );
        std::fs::write(committed.path().join("grid_ps.cso"), b"new").unwrap();
        let none: Vec<&str> = Vec::new();
        assert_eq!(stale_outputs(committed.path(), fresh.path()).unwrap(), none);
    }
}
