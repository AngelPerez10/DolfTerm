//! Workspace automation: `cargo xtask ci`, `shaders`, `icons`, `dist` and `bench`.
#![forbid(unsafe_code)]

mod budgets;
mod dist;
mod icons;
mod lines;
mod notices;
mod shaders;

use std::process::{Command, ExitCode};

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

use budgets::{Bound, check, criterion_mb_s, describe};

const CI_STEPS: &[&[&str]] = &[
    &["cargo", "fmt", "--all", "--", "--check"],
    &[
        "cargo",
        "clippy",
        "--workspace",
        "--all-targets",
        "--locked",
        "--",
        "-D",
        "warnings",
    ],
    // What only debug builds use must not be left over in the one people run.
    &[
        "cargo",
        "clippy",
        "--release",
        "--locked",
        "-p",
        "dolf-app",
        "-p",
        "dolf-setup",
        "--",
        "-D",
        "warnings",
    ],
    &["cargo", "test", "--workspace", "--locked"],
    &["cargo", "deny", "check"],
];

fn main() -> anyhow::Result<ExitCode> {
    let command = std::env::args().nth(1);
    if command.as_deref() == Some("ci") {
        ci()?;
        Ok(ExitCode::SUCCESS)
    } else if command.as_deref() == Some("shaders") {
        match std::env::args().nth(2).as_deref() {
            None => shaders::compile(false)?,
            Some("--check") => shaders::compile(true)?,
            Some(_) => {
                eprintln!("usage: cargo xtask shaders [--check]");
                return Ok(ExitCode::from(2));
            }
        }
        Ok(ExitCode::SUCCESS)
    } else if command.as_deref() == Some("icons") {
        match std::env::args().nth(2).as_deref() {
            None => icons::run(false)?,
            Some("--check") => icons::run(true)?,
            Some(_) => {
                eprintln!("usage: cargo xtask icons [--check]");
                return Ok(ExitCode::from(2));
            }
        }
        Ok(ExitCode::SUCCESS)
    } else if command.as_deref() == Some("dist") {
        dist::run()?;
        Ok(ExitCode::SUCCESS)
    } else if command.as_deref() == Some("bench") {
        bench()
    } else {
        eprintln!(
            "usage: cargo xtask <command>

commands:
  ci                 run the file-length check, fmt, clippy, test, deny, shaders --check and
                     icons --check
  shaders [--check]  compile the dolf-render HLSL into the versioned .cso files
                     (--check: fail if they are out of date)
  icons [--check]    rasterise assets/icon/dolfterm.svg into the versioned .ico and .res
                     (--check: fail if they are out of date)
  dist               build the installer in target/dist
  bench              run the benchmarks and enforce benches/budgets.toml"
        );
        Ok(ExitCode::from(2))
    }
}

fn ci() -> anyhow::Result<()> {
    println!("==> source file lengths");
    lines::check(Path::new("."))?;
    for step in CI_STEPS {
        let line = step.join(" ");
        println!("==> {line}");
        let status = Command::new(step[0])
            .args(&step[1..])
            .status()
            .with_context(|| format!("failed to launch `{line}`"))?;
        if !status.success() {
            bail!("`{line}` failed with {status}");
        }
    }
    // In-process, not a nested `cargo xtask` run.
    println!("==> cargo xtask shaders --check");
    shaders::compile(true)?;
    println!("==> cargo xtask icons --check");
    icons::run(true)
}

/// Criterion groups of `dolf-term`'s `parse` bench and the report metric each one feeds.
const CRITERION_METRICS: &[(&str, &str)] = &[
    ("parse_ascii", "parse_ascii_mb_s"),
    ("parse_sgr", "parse_sgr_mb_s"),
];

/// Where cargo and Criterion write, given `CARGO_TARGET_DIR`. Reading `target` whatever it says
/// could take the results of an earlier run for those of this one.
fn target_dir(configured: Option<OsString>) -> PathBuf {
    let configured = configured.filter(|dir| !dir.is_empty());
    configured.map_or_else(|| PathBuf::from("target"), PathBuf::from)
}

fn bench() -> anyhow::Result<ExitCode> {
    let budgets: BTreeMap<String, Bound> = toml::from_str(
        &std::fs::read_to_string("benches/budgets.toml")
            .context("cannot read benches/budgets.toml")?,
    )
    .context("invalid benches/budgets.toml")?;

    run_step(&[
        "cargo",
        "bench",
        "--locked",
        "-p",
        "dolf-term",
        "--bench",
        "parse",
    ])?;
    let target = target_dir(std::env::var_os("CARGO_TARGET_DIR"));
    let mut report = BTreeMap::new();
    for (group, metric) in CRITERION_METRICS {
        let path = target
            .join("criterion")
            .join(group)
            .join("advance_1mib/new/estimates.json");
        let json = std::fs::read_to_string(&path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        report.insert((*metric).to_string(), criterion_mb_s(&json)?);
    }

    let output = Command::new("cargo")
        .args([
            "run",
            "--release",
            "--locked",
            "-p",
            "dolf-bench",
            "--",
            "all",
        ])
        .stderr(std::process::Stdio::inherit())
        .output()
        .context("failed to launch dolf-bench")?;
    if !output.status.success() {
        bail!("dolf-bench failed with {}", output.status);
    }
    let system: BTreeMap<String, f64> = serde_json::from_slice(&output.stdout)
        .context("dolf-bench did not print a flat JSON object of numbers")?;
    report.extend(system);
    report.extend(gui_bench()?);

    let dir = target.join("bench");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;

    let violations = check(&report, &budgets);
    println!(
        "{:<32} | {:>12} | {:<14} | status",
        "metric", "value", "bound"
    );
    for (metric, bound) in &budgets {
        let value = report
            .get(metric)
            .map_or_else(|| "missing".to_string(), |v| format!("{v:.2}"));
        let status = if violations.iter().any(|v| &v.metric == metric) {
            "FAIL"
        } else {
            "OK"
        };
        println!(
            "{metric:<32} | {value:>12} | {:<14} | {status}",
            describe(bound)
        );
    }
    for (metric, value) in report.iter().filter(|(m, _)| !budgets.contains_key(*m)) {
        println!("{metric:<32} | {value:>12.2} | {:<14} | info", "-");
    }
    Ok(if violations.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

/// The GUI budgets: `dolfterm.exe` is built on its own (`-p dolf-app`, never a workspace build,
/// so no feature or dependency of another package can end up in it) and measured by
/// `dolf-uibench`, which launches `target/release/dolfterm.exe`.
fn gui_bench() -> anyhow::Result<BTreeMap<String, f64>> {
    run_step(&["cargo", "build", "--release", "--locked", "-p", "dolf-app"])?;
    let output = Command::new("cargo")
        .args(["run", "--release", "--locked", "-p", "dolf-uibench"])
        .stderr(std::process::Stdio::inherit())
        .output()
        .context("failed to launch dolf-uibench")?;
    if !output.status.success() {
        bail!("dolf-uibench failed with {}", output.status);
    }
    serde_json::from_slice(&output.stdout)
        .context("dolf-uibench did not print a flat JSON object of numbers")
}

fn run_step(step: &[&str]) -> anyhow::Result<()> {
    let line = step.join(" ");
    println!("==> {line}");
    let status = Command::new(step[0])
        .args(&step[1..])
        .status()
        .with_context(|| format!("failed to launch `{line}`"))?;
    if !status.success() {
        bail!("`{line}` failed with {status}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_are_read_where_cargo_writes_them() {
        assert_eq!(target_dir(None), Path::new("target"));
        assert_eq!(target_dir(Some(OsString::new())), Path::new("target"));
        let other = OsString::from(r"D:\build");
        assert_eq!(target_dir(Some(other)), Path::new(r"D:\build"));
    }
}
