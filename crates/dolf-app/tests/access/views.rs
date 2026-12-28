//! New session and Agent usage, as a client works with them. The agents are stand-ins.

use std::time::Duration;

use dolf_uiprobe::{AccessChange, AccessClient, AccessElement};

use super::common::access::{Reader, Seen};
use super::common::{Dolfterm, SHELL_START};

fn value<'a>(seen: &'a Seen, tag: &str) -> &'a str {
    seen.one(tag).value.as_deref().unwrap_or_default()
}

/// Opens the menu of the selector `tag`.
fn open_menu(reader: &Reader<'_>, tag: &str) -> Seen {
    let open = |client: &AccessClient, s: &Seen| {
        if s.one(tag).is("collapsed") {
            client.expand(s.one(tag), true).unwrap();
        }
    };
    reader.ask(tag, open, |s| s.one(tag).is("expanded"))
}

#[test]
fn an_agent_is_chosen_asked_and_started() {
    // What is written reaches the agent whole, and the log not at all.
    const PROMPT: &str = "fix the login & \"tests\" \u{f1}";
    let app = Dolfterm::launch_with_agents(&["claude", "codex"]);
    let hwnd = app.ready_window();
    let reader = Reader::connect(&app, hwnd);
    let listener = reader.client.listen().unwrap();
    let seen = reader.press("new-session", |s| s.find("prompt").is_some());
    let folder = seen.named("session-folder", app.work_dir().to_str().unwrap());
    assert!(folder.is("press"), "{seen:?}");
    reader.focused("the prompt", |s| s.focused() == Some("prompt"));

    let seen = open_menu(&reader, "agent");
    let (heard, found) = listener.wait_for(
        &AccessChange::Expanded("agent".to_owned()),
        Duration::from_secs(5),
    );
    assert!(found, "{heard:?}");
    let items = seen.names("menu-item");
    assert!(items.iter().any(|n| n.starts_with("codex")), "{items:?}");
    let codex = |client: &AccessClient, s: &Seen| {
        let named = |e: &&AccessElement| e.tag == "menu-item" && e.name.starts_with("codex");
        if let Some(item) = s.0.iter().find(named) {
            let _ = client.select(item);
        }
    };
    let seen = reader.ask("codex", codex, |s| value(s, "agent") == "codex");
    assert_eq!(seen.find("menu").map(|e| e.tag.as_str()), None);

    // A menu closes as it opens; closed again, nothing changes.
    let seen = open_menu(&reader, "permissions");
    assert!(seen.count("menu-item") >= 2, "{seen:?}");
    let fold = |client: &AccessClient, s: &Seen| {
        client.expand(s.one("permissions"), false).unwrap();
    };
    let closed = |s: &Seen| s.one("permissions").is("collapsed") && s.find("menu").is_none();
    reader.ask("the menu did not close", fold, closed);
    // Going to the prompt closes one too, as a click there does.
    open_menu(&reader, "agent");
    let go = |client: &AccessClient, s: &Seen| client.focus(s.one("prompt")).unwrap();
    reader.ask("the menu stays", go, |s| s.find("menu").is_none());

    // Nothing is left of a text that is only controls: it takes the place of the other all the same.
    reader.write("prompt", "something else");
    let bell = |client: &AccessClient, s: &Seen| {
        client.set_value(s.one("prompt"), "\u{7}").unwrap();
    };
    reader.ask("the text stays", bell, |s| value(s, "prompt").is_empty());
    reader.write("prompt", PROMPT);
    reader.press("start-agent", |s| s.find("new-session-view").is_none());
    let asked = app.wait_asked(SHELL_START).expect("the agent did not run");
    assert_eq!(asked.last(), Some(&format!("{PROMPT:?}")), "{asked:?}");
    let log = app.log_text();
    assert!(log.contains("access request"), "nothing was asked");
    assert!(!log.contains("fix the login"), "the prompt is in the log");
    app.close(hwnd);
}

#[test]
fn a_terminal_opens_from_new_session() {
    let app = Dolfterm::launch_with_agents(&[]);
    let hwnd = app.ready_window();
    let reader = Reader::connect(&app, hwnd);
    let seen = reader.press("new-tab", |s| s.find("prompt").is_some());
    assert!(seen.one("start-agent").is("disabled"), "{seen:?}");
    assert!(
        reader.client.press(seen.one("start-agent")).is_err(),
        "a disabled button was pressed"
    );
    reader.press("open-terminal", |s| s.count("terminal") == 1);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    app.close(hwnd);
}

#[test]
fn agent_usage_says_its_figures_and_filters() {
    let app = Dolfterm::launch_with_test_host_and(None, &["--dev-usage-fixture"]);
    let hwnd = app.ready_window();
    let reader = Reader::connect(&app, hwnd);
    let seen = reader.press("usage", |s| s.find("usage-view").is_some());
    println!("{seen:?}");
    let figures = seen.names("figure").join("\n");
    for figure in ["INPUT TOKENS", "OUTPUT TOKENS", "EST. COST", "TASKS"] {
        assert!(figures.contains(figure), "{figures}");
    }
    let range = |client: &AccessClient, s: &Seen| {
        let _ = client.select(s.named("range-choice", "30 days"));
    };
    let seen = reader.ask("30 days", range, |s| {
        s.named("range-choice", "30 days").is("selected")
    });
    let all = seen.names("figure").join("\n");
    assert_ne!(all, figures);

    let agent = |client: &AccessClient, s: &Seen| {
        let _ = client.select(s.named("agent-usage", "codex"));
    };
    let seen = reader.ask("codex", agent, |s| {
        s.named("agent-usage", "codex").is("selected")
    });
    assert_ne!(seen.names("figure").join("\n"), all);
    // Chosen again it stays; pressed, as with a click, it is let go.
    reader
        .client
        .select(seen.named("agent-usage", "codex"))
        .unwrap();
    let seen = reader.seen();
    assert!(seen.named("agent-usage", "codex").is("selected"));
    let press = |client: &AccessClient, s: &Seen| {
        let codex = s.named("agent-usage", "codex");
        if codex.is("selected") {
            client.press(codex).unwrap();
        }
    };
    let seen = reader.ask("every agent", press, |s| {
        s.named("agent-usage", "codex").is("unselected")
    });
    assert_eq!(seen.names("figure").join("\n"), all);
    reader.press("usage-close", |s| s.find("usage-view").is_none());
    app.close(hwnd);
}
