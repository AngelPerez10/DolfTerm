//! A session of `ssh` with another shell: what is typed, a resize, an interrupt and the way out
//! go through it. The server is the one of Windows, for this test alone: it only listens to this
//! computer, with keys made for it, and nothing of the user's `ssh` is read or written.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::{cmd, spec, wait_exit, wait_screen};
use dolf_platform::console::accept_ctrl_c;
use dolf_session::{ExitStatus, Session, SessionId};
use dolf_term::{GridSize, Key, KeyEvent, Modifiers};

const LONG: Duration = Duration::from_secs(20);

struct Server {
    child: Child,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Makes the key `name` of `dir`, without a password.
fn make_key(tools: &Path, dir: &Path, name: &str) {
    let made = Command::new(tools.join("ssh-keygen.exe"))
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f"])
        .arg(dir.join(name))
        .status();
    assert!(made.unwrap().success());
}

impl Server {
    fn start(tools: &Path, dir: &Path) -> Server {
        make_key(tools, dir, "host");
        make_key(tools, dir, "user");
        // Free a moment ago: nobody else takes it so soon.
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let folder = dir.to_str().unwrap().replace('\\', "/");
        let settings = format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey \"{folder}/host\"\n\
             AuthorizedKeysFile \"{folder}/user.pub\"\nPidFile none\nStrictModes no\n\
             PasswordAuthentication no\nKbdInteractiveAuthentication no\n"
        );
        fs::write(dir.join("settings"), settings).unwrap();
        let log = fs::File::create(dir.join("server.log")).unwrap();
        let child = Command::new(tools.join("sshd.exe"))
            .args(["-D", "-e", "-f"])
            .arg(dir.join("settings"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        let mut server = Server { child, port };
        let deadline = Instant::now() + LONG;
        while TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err() {
            let ended = server.child.try_wait().unwrap();
            let log = || fs::read_to_string(dir.join("server.log")).unwrap_or_default();
            assert!(ended.is_none(), "the server ended: {}", log());
            assert!(Instant::now() < deadline, "no server: {}", log());
            std::thread::sleep(Duration::from_millis(50));
        }
        server
    }
}

fn openssh() -> Option<PathBuf> {
    let tools = cmd().with_file_name("OpenSSH");
    let all = ["ssh.exe", "sshd.exe", "ssh-keygen.exe"];
    let found = all.iter().all(|tool| tools.join(tool).is_file());
    if !found {
        eprintln!("SKIP: the ssh client and server of Windows are not both installed");
    }
    found.then_some(tools)
}

#[track_caller]
fn see(session: &Session, what: &str, is_there: impl Fn(&str) -> bool) {
    let seen = wait_screen(session, is_there, LONG);
    let screen = session.with_terminal(|t| t.screen_text());
    assert!(seen, "{what} was not seen:\n{screen}");
}

/// Whether a row of `screen` is `text` and nothing else.
fn has_row(screen: &str, text: &str) -> bool {
    screen.lines().any(|line| line.trim_end() == text)
}

#[test]
fn a_remote_shell_is_used_like_one_of_here() {
    let Some(tools) = openssh() else {
        return;
    };
    accept_ctrl_c().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&tools, dir.path());
    let user = std::env::var("USERNAME").unwrap();
    let port = server.port.to_string();
    let key = dir.path().join("user").display().to_string();
    let known = format!(
        "UserKnownHostsFile=\"{}\"",
        dir.path().join("known").display()
    );
    let target = format!("{user}@127.0.0.1");
    #[rustfmt::skip]
    let args = [
        "-F", "none", "-p", &port, "-i", &key, "-o", &known,
        "-o", "StrictHostKeyChecking=accept-new", "-o", "IdentitiesOnly=yes", "-o", "BatchMode=yes",
        "-tt", &target, "cmd.exe /d /q /k prompt ready$g",
    ];
    let (tx, rx) = mpsc::channel();
    let id = SessionId(1);
    let session = Session::spawn(id, spec(tools.join("ssh.exe"), &args, 100, 30), tx).unwrap();
    let line = |text: &str| session.write(format!("{text}\r").into()).unwrap();
    see(&session, "the prompt", |s| s.trim_end().ends_with("ready>"));

    line("echo \u{f1}and\u{fa}-%PROMPT:~0,5%");
    see(&session, "what it says", |s| {
        has_row(s, "\u{f1}and\u{fa}-ready")
    });

    session.resize(GridSize::new(77, 33)).unwrap();
    // The other side learns it from a message of its own, after the one of here.
    let deadline = Instant::now() + LONG;
    let mut told = false;
    while !told && Instant::now() < deadline {
        line("cls & mode con");
        told = wait_screen(&session, |s| s.contains(" 77"), Duration::from_secs(2));
    }
    assert!(told, "{}", session.with_terminal(|t| t.screen_text()));

    line("cls & ping -t 127.0.0.1");
    see(&session, "its answers", |s| {
        s.matches("127.0.0.1").count() > 3
    });
    let mods = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    let key = Key::Char('c');
    let event = KeyEvent {
        key,
        mods,
        vk: 0,
        scan: 0,
    };
    session.send_key(&event).unwrap();
    see(&session, "the prompt again", |s| {
        s.trim_end().ends_with("ready>")
    });

    line("exit");
    let (status, _) = wait_exit(&rx, id, LONG).expect("ssh did not end");
    // With a terminal, the server of Windows answers 0 whatever the shell ended with.
    assert_eq!(status, ExitStatus::Exited(0));
}
