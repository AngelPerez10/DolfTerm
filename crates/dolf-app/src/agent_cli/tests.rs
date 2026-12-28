use std::fs;

use dolf_platform::{Hive, build_command_line};

use super::*;

/// A computer with only the files of a temporary folder on its `PATH`.
struct Computer {
    dir: tempfile::TempDir,
    path: Vec<&'static str>,
}

impl Computer {
    fn with(path: &[&'static str], files: &[(&str, &str)]) -> Computer {
        let dir = tempfile::tempdir().unwrap();
        for (file, text) in files {
            let file = dir.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        Computer {
            dir,
            path: path.to_vec(),
        }
    }

    fn at(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }

    fn start(&self, agent: &'static str, permissions: Permissions, prompt: &str) -> Vec<String> {
        let start = AgentStart {
            agent,
            permissions,
            prompt: prompt.to_owned(),
        };
        let program = command(&start, self).expect("it can be started");
        let args = program.args.iter().map(|a| a.to_string_lossy());
        std::iter::once(program.path.to_string_lossy())
            .chain(args)
            .map(|s| s.replace(&*self.dir.path().to_string_lossy(), "."))
            .collect()
    }
}

impl SystemView for Computer {
    fn env_var(&self, key: &str) -> Option<OsString> {
        let dirs = self.path.iter().map(|p| {
            // An entry that says so stays relative.
            p.strip_prefix("relative:")
                .map_or_else(|| self.at(p), PathBuf::from)
        });
        (key == "PATH").then(|| std::env::join_paths(dirs).unwrap())
    }
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }
    fn reg_string(&self, _: Hive, _: &str, _: &str) -> Option<String> {
        None
    }
    fn reg_dword(&self, _: Hive, _: &str, _: &str) -> Option<u32> {
        None
    }
    fn reg_subkeys(&self, _: Hive, _: &str) -> Vec<String> {
        Vec::new()
    }
}

/// What pnpm 11 writes, with other folders.
const PNPM: &str = "@SETLOCAL\r\n@IF NOT DEFINED NODE_PATH (\r\n  @SET \"NODE_PATH=C:\\x\\node_modules\\@openai\\codex\\node_modules\"\r\n)\r\n@IF EXIST \"%~dp0\\node.exe\" (\r\n  \"%~dp0\\node.exe\"  \"%~dp0\\..\\global\\v11\\3ee\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n) ELSE (\r\n  @SET PATHEXT=%PATHEXT:;.JS;=;%\r\n  node  \"%~dp0\\..\\global\\v11\\3ee\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n)\r\n";
const PNPM_SCRIPT: &str = r"global\v11\3ee\node_modules\@openai\codex\bin\codex.js";

/// What npm writes.
const NPM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n";
const NPM_SCRIPT: &str = r"npm\node_modules\@openai\codex\bin\codex.js";

#[test]
fn each_agent_is_started_with_what_was_checked() {
    let pc = Computer::with(&["bin"], &[(r"bin\claude.exe", ""), (r"bin\codex.exe", "")]);
    let fix = "fix the login";
    let claude = r".\bin\claude.exe";
    let codex = r".\bin\codex.exe";
    for (agent, permissions, expected) in [
        (
            "claude",
            Permissions::Ask,
            vec![claude, "--permission-mode", "manual", fix],
        ),
        ("claude", Permissions::Settings, vec![claude, fix]),
        (
            "claude",
            Permissions::Full,
            vec![claude, "--permission-mode", "bypassPermissions", fix],
        ),
        (
            "codex",
            Permissions::Ask,
            vec![
                codex,
                "--sandbox",
                "read-only",
                "--ask-for-approval",
                "on-request",
                fix,
            ],
        ),
        ("codex", Permissions::Settings, vec![codex, fix]),
        (
            "codex",
            Permissions::Full,
            vec![codex, "--dangerously-bypass-approvals-and-sandbox", fix],
        ),
    ] {
        assert_eq!(pc.start(agent, permissions, fix), expected);
    }
    assert_eq!(pc.start("claude", Permissions::Settings, " \n "), [claude]);
    assert_eq!(Permissions::default(), Permissions::Ask);
}

#[test]
fn a_prompt_is_never_an_option_nor_an_order() {
    let said = |p: &str| prompt_argument(p).map(|a| a.into_string().unwrap());
    for (prompt, argument) in [
        (
            "--dangerously-skip-permissions",
            " --dangerously-skip-permissions",
        ),
        ("-p hello", " -p hello"),
        ("--", " --"),
        ("update", " update"),
        ("mcp", " mcp"),
        ("  update\n", " update"),
        ("mcp-server", " mcp-server"),
        ("update everything", "update everything"),
        ("/init", "/init"),
        ("¿qué?", "¿qué?"),
        ("a\nb", "a\nb"),
    ] {
        assert_eq!(said(prompt).as_deref(), Some(argument), "{prompt:?}");
    }
    assert_eq!(said(""), None);
    assert_eq!(said("\r\n\t "), None);
}

#[test]
fn the_script_of_a_package_manager_runs_with_node() {
    let pc = Computer::with(
        &["bin", "nodejs"],
        &[
            (r"bin\codex.cmd", PNPM),
            (PNPM_SCRIPT, ""),
            (r"nodejs\node.exe", ""),
        ],
    );
    let node = r".\nodejs\node.exe";
    let script = format!(r".\{PNPM_SCRIPT}");
    assert!(can_start("codex", &pc));
    assert_eq!(
        pc.start("codex", Permissions::Settings, "go on"),
        [node, &script, "go on"]
    );
    // The `node` beside the batch file goes first.
    let pc = Computer::with(
        &["npm", "nodejs"],
        &[
            (r"npm\codex.cmd", NPM),
            (NPM_SCRIPT, ""),
            (r"npm\node.exe", ""),
            (r"nodejs\node.exe", ""),
        ],
    );
    let expected = [r".\npm\node.exe".to_owned(), format!(r".\{NPM_SCRIPT}")];
    assert_eq!(pc.start("codex", Permissions::Settings, ""), expected);
}

/// The agent that starts is the one that the user gets writing its name in a terminal.
#[test]
fn the_first_folder_of_the_path_wins() {
    let files = [
        (r"npm\codex.cmd", NPM),
        (NPM_SCRIPT, ""),
        (r"nodejs\node.exe", ""),
        (r"old\codex.exe", ""),
    ];
    let script = format!(r".\{NPM_SCRIPT}");
    let pc = Computer::with(&["empty", "npm", "nodejs", "old"], &files);
    let started = pc.start("codex", Permissions::Settings, "");
    assert_eq!(started, [r".\nodejs\node.exe", &script]);
    let pc = Computer::with(&["old", "npm", "nodejs"], &files);
    let started = pc.start("codex", Permissions::Settings, "");
    assert_eq!(started, [r".\old\codex.exe"]);
    // In one folder, an executable goes before a batch file.
    let both = [files[0], files[1], files[2], (r"npm\codex.exe", "")];
    let pc = Computer::with(&["npm", "nodejs"], &both);
    let started = pc.start("codex", Permissions::Settings, "");
    assert_eq!(started, [r".\npm\codex.exe"]);
    // One that is not understood is not skipped for another version.
    let odd = [(r"npm\codex.cmd", "@echo off"), files[3]];
    assert!(!can_start("codex", &Computer::with(&["npm", "old"], &odd)));
    let odd = [(r"npm\codex.bat", NPM), files[3]];
    assert!(!can_start("codex", &Computer::with(&["npm", "old"], &odd)));
    // Nor one that PowerShell alone would run, nor what is beside it.
    let odd = [(r"npm\codex.ps1", ""), files[3]];
    assert!(!can_start("codex", &Computer::with(&["npm", "old"], &odd)));
    let odd = [(r"old\codex.ps1", ""), files[3]];
    assert!(!can_start("codex", &Computer::with(&["old"], &odd)));
    // Where there are both, `cmd` and PowerShell run the `.bat`.
    let odd = [files[0], files[1], files[2], (r"npm\codex.bat", "")];
    let pc = Computer::with(&["npm", "nodejs"], &odd);
    assert!(!can_start("codex", &pc));
    // npm writes three files that run the same.
    let npm = [files[0], files[1], files[2], (r"npm\codex.ps1", "")];
    let pc = Computer::with(&["npm", "nodejs"], &npm);
    let started = pc.start("codex", Permissions::Settings, "");
    assert_eq!(started, [r".\nodejs\node.exe", &script]);
}

#[test]
fn what_is_not_understood_is_not_started() {
    let node = (r"nodejs\node.exe", "");
    let npm = |shim: &str, script: &str| {
        let files = [(r"npm\codex.cmd", shim), (script, ""), node];
        can_start("codex", &Computer::with(&["npm", "nodejs"], &files))
    };
    assert!(npm(NPM, NPM_SCRIPT));
    let evil = |path: &str| format!("\"%dp0%\\{path}\" %*");
    for (shim, script) in [
        // Another script, or no script at all.
        (evil(r"evil.js"), r"npm\evil.js"),
        (
            evil(r"evilnode_modules\@openai\codex\bin\codex.js"),
            r"npm\evilnode_modules\@openai\codex\bin\codex.js",
        ),
        (
            evil(r"%TEMP%\node_modules\@openai\codex\bin\codex.js"),
            NPM_SCRIPT,
        ),
        (
            evil(r"\\server\s\node_modules\@openai\codex\bin\codex.js"),
            NPM_SCRIPT,
        ),
        (
            evil(r"C:\node_modules\@openai\codex\bin\codex.js"),
            NPM_SCRIPT,
        ),
        (NPM.replace("%dp0%", r"\\server\share"), NPM_SCRIPT),
        (String::new(), NPM_SCRIPT),
        (format!("{NPM}{}", " ".repeat(64 * 1024)), NPM_SCRIPT),
        // The script is gone.
        (NPM.to_owned(), r"npm\other.js"),
    ] {
        assert!(!npm(&shim, script), "{script}: {shim:.90}");
    }
    // Without `node`, from a relative folder, a batch file of an agent that has none, and an
    // agent whose arguments nobody checked.
    let no_node = Computer::with(&["npm"], &[(r"npm\codex.cmd", NPM), (NPM_SCRIPT, "")]);
    assert!(!can_start("codex", &no_node));
    let relative = Computer::with(
        &["relative:npm", "nodejs"],
        &[(r"npm\codex.cmd", NPM), (NPM_SCRIPT, ""), node],
    );
    assert!(!can_start("codex", &relative));
    let others = Computer::with(
        &["bin", "nodejs"],
        &[(r"bin\claude.cmd", NPM), (r"bin\gemini.exe", ""), node],
    );
    assert!(!can_start("claude", &others));
    assert!(!can_start("gemini", &others));
}

/// Whatever the user writes reaches the program as one argument, as it was.
#[test]
fn the_command_line_gives_the_prompt_back() {
    let pc = Computer::with(&["bin"], &[(r"bin\claude.exe", "")]);
    for prompt in [
        r#"say "hi" & del /q %USERPROFILE% | more > x ^ $(whoami) `id`"#,
        r"ends in a bar \",
        r#"\\" \\\" two "quotes"#,
        "line one\nline two\r\n\tthree",
        "ñandú 🦀 e\u{301}",
        &"x y".repeat(1333),
    ] {
        let start = AgentStart {
            agent: "claude",
            permissions: Permissions::Settings,
            prompt: prompt.to_owned(),
        };
        let program = command(&start, &pc).unwrap();
        let line = build_command_line(&program.path, &program.args).unwrap();
        let line = String::from_utf16(&line[..line.len() - 1]).unwrap();
        assert_eq!(split(&line).last().unwrap(), prompt);
        assert!(line.encode_utf16().count() < 32_767);
        assert!(!format!("{start:?}").contains("say"));
    }
}

/// The rules of `CommandLineToArgvW` for what follows the program.
fn split(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut chars = line.chars().peekable();
    while chars.peek().is_some() {
        let (mut arg, mut quoted, mut bars) = (String::new(), false, 0);
        for c in chars.by_ref() {
            match c {
                '\\' => bars += 1,
                '"' => {
                    arg.push_str(&"\\".repeat(bars / 2));
                    if bars % 2 == 1 {
                        arg.push('"');
                    } else {
                        quoted = !quoted;
                    }
                    bars = 0;
                }
                _ => {
                    arg.push_str(&"\\".repeat(bars));
                    bars = 0;
                    if !quoted && (c == ' ' || c == '\t') {
                        break;
                    }
                    arg.push(c);
                }
            }
        }
        arg.push_str(&"\\".repeat(bars));
        args.push(arg);
    }
    args
}
