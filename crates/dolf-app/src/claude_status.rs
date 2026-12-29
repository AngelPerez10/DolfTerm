//! Claude Code sends its status JSON to this executable over stdin, only for
//! sessions started by New session. There is no persistent settings edit.

use std::env;
use std::ffi::OsString;
use std::path::{Component, Path, Prefix};
use std::time::{SystemTime, UNIX_EPOCH};

use dolf_platform::paths;
use dolf_session::Program;
use dolf_usage::claude_status;

pub(crate) const FLAG: &str = "--claude-status-line";

/// Called before any log, GUI or session is opened. Never print the source JSON
/// (it may contain the workspace and information unrelated to the two limits).
pub(crate) fn receive() {
    if env::var("TERM_PROGRAM").as_deref() != Ok("DolfTerm")
        || env::var("DOLFTERM_SESSION")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .is_none()
    {
        return;
    }
    let Some(dir) = destination() else { return };
    let Some(now) = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
    else {
        return;
    };
    let _ = claude_status::receive(std::io::stdin().lock(), &dir, now);
}

fn destination() -> Option<std::path::PathBuf> {
    let extra = env::args_os().skip(2);
    #[cfg(debug_assertions)]
    if extra.len() != 0 {
        return crate::parse_args(extra).ok()?.test_host_dir;
    }
    if extra.len() != 0 || !crate::load_config(None).agent_usage {
        return None;
    }
    paths::data_dir()
}

/// Claude runs this command in Git Bash or PowerShell. Use only the current
/// absolute, local executable, with a conservative alphabet accepted by both.
/// Never add a user argument, a project name or an environment expansion.
fn settings(exe: &Path) -> Option<OsString> {
    if !exe.is_absolute()
        || !matches!(exe.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
    {
        return None;
    }
    let path = exe.to_str()?.replace('\\', "/");
    if !exe
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        || path.len() > 2048
        || path[2..].contains(':')
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b":/._-".contains(&b))
        || exe.components().any(|c| matches!(c, Component::ParentDir))
    {
        return None;
    }
    Some(format!(r#"{{"statusLine":{{"type":"command","command":"{path} {FLAG}"}}}}"#).into())
}

fn attach(program: &mut Program, json: OsString) {
    // Keep the quoted prompt as the last single argument of the native executable.
    program
        .args
        .splice(0..0, [OsString::from("--settings"), json]);
}

/// Runs only on the starter thread, after the selected folder has been checked.
/// Keep custom profiles and configured status lines untouched.
pub(crate) fn supply(program: &mut Program, folder: &Path) {
    if env::var_os("CLAUDE_CONFIG_DIR").is_some() {
        return;
    }
    if let Some(json) = env::current_exe().ok().and_then(|p| settings(&p))
        && let Some(home) = paths::home_dir()
        && claude_status::can_supply_status(&home, folder)
    {
        attach(program, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_only_settings_have_a_fixed_executable_and_no_user_text() {
        let input = settings(Path::new(r"C:\agent-test\DolfTerm.exe")).unwrap();
        let val: serde_json::Value = serde_json::from_str(input.to_str().unwrap()).unwrap();
        assert_eq!(
            val,
            serde_json::json!({"statusLine":{
                "type":"command","command":"C:/agent-test/DolfTerm.exe --claude-status-line"
            }})
        );
        let prompt = OsString::from(r#"check & echo "a" %PATH% $HOME"#);
        let mut cli = Program {
            env: Vec::new(),
            path: r"C:\apps\claude.exe".into(),
            args: vec!["--permission-mode".into(), "manual".into(), prompt.clone()],
        };
        attach(&mut cli, input.clone());
        assert_eq!(
            cli.args,
            vec![
                OsString::from("--settings"),
                input,
                "--permission-mode".into(),
                "manual".into(),
                prompt
            ]
        );
    }

    #[test]
    fn an_unsafe_status_command_is_omitted() {
        for path in [
            r"\\host\share\x.exe",
            r"\\?\C:\x.exe",
            r"relative.exe",
            r"C:\x\..\y.exe",
            r"C:\x;$HOME\app.exe",
            r"C:\file:ads.exe",
            r"C:\x&bad.exe",
            r"C:\%PATH%\app.exe",
            r"C:\a b\app.exe",
            r"C:\x.cmd",
        ] {
            assert_eq!(settings(Path::new(path)), None, "{path}");
        }
    }
}
