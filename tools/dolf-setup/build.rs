//! Embeds what the installer carries, the program and the notices of its dependencies, which
//! `cargo xtask dist` names in two variables. Without them (any other build) both are empty, and
//! the installer says so instead of installing.
//!
//! It has the manifest and the icon of the app: without a manifest Windows would take a program
//! called "setup" for an old installer and ask for an administrator.

use std::path::PathBuf;

fn main() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default());
    for (var, name) in [
        ("DOLFTERM_PROGRAM", "program.bin"),
        ("DOLFTERM_NOTICES", "notices.txt"),
    ] {
        println!("cargo::rerun-if-env-changed={var}");
        let mut content = Vec::new();
        if let Some(file) = std::env::var_os(var).map(PathBuf::from) {
            println!("cargo::rerun-if-changed={}", file.display());
            match std::fs::read(&file) {
                Ok(read) => content = read,
                Err(err) => println!("cargo::error=cannot read {}: {err}", file.display()),
            }
        }
        if let Err(err) = std::fs::write(out.join(name), content) {
            println!("cargo::error=cannot write {name}: {err}");
        }
    }

    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
        let app = here.join("../../crates/dolf-app");
        let manifest = app.join("dolfterm.exe.manifest");
        let icon = app.join("res/dolfterm.res");
        println!("cargo::rerun-if-changed={}", manifest.display());
        println!("cargo::rerun-if-changed={}", icon.display());
        println!("cargo::rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo::rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
        println!("cargo::rustc-link-arg-bins=/MANIFESTUAC:NO");
        println!("cargo::rustc-link-arg-bins={}", icon.display());
    }
}
