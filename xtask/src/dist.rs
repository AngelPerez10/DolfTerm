//! `cargo xtask dist`: the installer that people download, in `target/dist`.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};

use crate::notices;

/// Builds the app, and then the installer with it and its notices inside.
pub(crate) fn run() -> anyhow::Result<()> {
    // Absolute: a build script would read a relative path from its own folder.
    let dist = std::path::absolute("target/dist").context("no current folder")?;
    std::fs::create_dir_all(&dist).with_context(|| dist.display().to_string())?;
    let notices = dist.join("THIRD-PARTY.txt");
    std::fs::write(&notices, notices::collect()?).context("cannot write the notices")?;

    let builder = Builder::new(dist.join("build"))?;
    builder.build("dolf-app", &[])?;
    let release = builder.target.join("release");
    let carried = [
        ("DOLFTERM_PROGRAM", release.join("dolfterm.exe")),
        ("DOLFTERM_NOTICES", notices),
    ];
    builder.build("dolf-setup", &carried)?;

    let name = format!("DolfTerm-{}-setup.exe", env!("CARGO_PKG_VERSION"));
    let setup = dist.join(name);
    std::fs::copy(release.join("dolfterm-setup.exe"), &setup).context("cannot copy it")?;
    println!("{}", setup.display());
    Ok(())
}

struct Builder {
    /// Its own: whoever builds may have `target/release/dolfterm.exe` open, and Windows does not
    /// write over a program that runs.
    target: PathBuf,
    /// Added to the flags of `.cargo/config.toml`. Any variable of whoever builds would replace
    /// both, and with them the protections of the program: they are not passed on.
    flags: String,
}

impl Builder {
    fn new(target: PathBuf) -> anyhow::Result<Builder> {
        let here = std::env::current_dir().context("no current folder")?;
        let cargo = std::env::var_os("CARGO_HOME").map(PathBuf::from);
        let cargo = cargo.or_else(|| Some(std::env::home_dir()?.join(".cargo")));
        let cargo = cargo.context("no home folder")?;
        Ok(Builder {
            target,
            flags: private_paths(&[(&cargo, "cargo"), (&here, "dolfterm")]),
        })
    }

    fn build(&self, package: &str, vars: &[(&str, PathBuf)]) -> anyhow::Result<()> {
        println!("==> {package}");
        let status = Command::new("cargo")
            .args(["build", "--release", "--locked", "-p", package])
            .arg("--target-dir")
            .arg(&self.target)
            .args(["--config", &self.flags])
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env_remove("CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS")
            .envs(vars.iter().map(|(name, value)| (name, value)))
            .status()
            .context("failed to launch `cargo build`")?;
        if !status.success() {
            bail!("{package} was not built: {status}");
        }
        Ok(())
    }
}

/// The setting that keeps the folders of whoever builds, and so their user name, out of what
/// others download: each of `folders` is called another name in the messages of a panic, and the
/// debug file only by its own.
fn private_paths(folders: &[(&Path, &str)]) -> String {
    let renamed = folders
        .iter()
        .map(|(folder, name)| format!("--remap-path-prefix={}={name}", folder.display()));
    let flags = renamed
        .chain(["-Clink-arg=/PDBALTPATH:%_PDB%".to_owned()])
        .map(toml::Value::String);
    let flags = toml::Value::Array(flags.collect());
    format!("target.x86_64-pc-windows-msvc.rustflags={flags}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_are_renamed_in_valid_toml() {
        let home = Path::new(r"C:\Users\O'Brien\.cargo");
        let setting = private_paths(&[(home, "cargo")]);
        assert!(!setting.contains('\n'));
        let read: toml::Table = setting.parse().unwrap();
        let flags = &read["target"]["x86_64-pc-windows-msvc"]["rustflags"];
        assert_eq!(
            flags[0].as_str(),
            Some(r"--remap-path-prefix=C:\Users\O'Brien\.cargo=cargo")
        );
        assert_eq!(flags[1].as_str(), Some("-Clink-arg=/PDBALTPATH:%_PDB%"));
    }
}
