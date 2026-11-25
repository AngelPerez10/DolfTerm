//! Embeds `dolfterm.exe.manifest` in the binary with the MSVC linker alone (security rule S1):
//! `asInvoker` without UI access, the Windows 10/11 `supportedOS` and per-monitor v2 DPI
//! awareness. No resource compiler and no extra dependencies.

fn main() {
    let manifest =
        std::path::Path::new(&std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default())
            .join("dolfterm.exe.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc");
    if !msvc {
        return;
    }
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
        manifest.display()
    );
    // The manifest carries its own trustInfo; the linker must not add a second one.
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
}
