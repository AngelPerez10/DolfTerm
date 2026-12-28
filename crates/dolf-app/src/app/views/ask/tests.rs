use std::path::PathBuf;

use dolf_render::LogoId;
use dolf_ui::{AGENTS, Composition, NewSessionHit, OnEnter, Permissions, Problem};

use super::NewSessionState;
use crate::agent_cli::{AgentStart, FoundAgents};
use crate::app::views::agent_index;

fn logo(name: &str) -> LogoId {
    AGENTS[agent_index(Some(name)).unwrap()].1
}

fn found(on_path: &[&str], startable: &[&str]) -> FoundAgents {
    let logos = |names: &[&str]| names.iter().map(|name| logo(name)).collect();
    FoundAgents {
        on_path: logos(on_path),
        startable: logos(startable),
    }
}

fn view(prompt: &str) -> NewSessionState {
    let mut view = NewSessionState::new(PathBuf::from(r"C:\dev"));
    view.prompt.insert(prompt);
    view
}

#[test]
fn the_agent_gets_the_prompt_and_the_permissions_of_the_view() {
    let found = found(&["claude", "codex"], &["claude", "codex"]);
    let mut view = view("fix the login");
    let start = |agent, permissions| AgentStart {
        agent,
        permissions,
        prompt: "fix the login".into(),
    };
    // Nobody chose: the first one, and it asks before it does anything.
    assert_eq!(
        view.agent_start(&found),
        Some(start("claude", Permissions::Ask))
    );
    view.selected_agent = agent_index(Some("codex"));
    view.permissions = Permissions::Full;
    assert_eq!(
        view.agent_start(&found),
        Some(start("codex", Permissions::Full))
    );
}

#[test]
fn an_agent_nobody_checked_is_not_started_nor_replaced_by_another() {
    let found = found(&["claude", "gemini"], &["claude"]);
    let mut view = view("fix the login");
    view.selected_agent = agent_index(Some("gemini"));
    assert_eq!(view.agent_start(&found), None);
    assert_eq!(view.model(&found, true).on_enter(), OnEnter::Nothing);
    // It is not on this computer any more: the one the view shows now is another.
    let left = self::found(&["claude"], &["claude"]);
    assert_eq!(view.agent_start(&left).unwrap().agent, "claude");
    assert_eq!(view.model(&left, true).on_enter(), OnEnter::StartAgent);
}

#[test]
fn without_agents_nothing_starts() {
    let none = FoundAgents::default();
    assert_eq!(view("fix the login").agent_start(&none), None);
    let enter = |prompt| view(prompt).model(&none, true).on_enter();
    assert_eq!(enter("fix the login"), OnEnter::Nothing);
    // Spaces ask for nothing.
    assert_eq!(enter(" \n "), OnEnter::OpenTerminal);
}

/// What the IME still composes is not in the prompt: sending now would lose the end of it.
#[test]
fn nothing_is_sent_while_the_ime_composes() {
    let found = found(&["claude"], &["claude"]);
    let mut view = view("fix ");
    let compose = |text: &str| {
        Some(Composition {
            text: text.to_owned(),
            cursor: 0,
        })
    };
    view.prompt.set_composition(compose("にほ"));
    assert!(view.agent_start(&found).is_none());
    assert!(view.is_composing_on(Some(NewSessionHit::Send)));
    assert!(!view.is_composing_on(Some(NewSessionHit::Folder)));
    view.prompt.set_composition(None);
    assert!(view.agent_start(&found).is_some());
    assert!(!view.is_composing_on(Some(NewSessionHit::Send)));
}

#[test]
fn only_an_agent_the_user_chose_is_remembered() {
    let mut view = view("");
    assert_eq!(view.picked_agent(), None);
    view.selected_agent = Some(1);
    assert_eq!(view.picked_agent(), Some(AGENTS[1].0));
}

/// The note says why the agent did not start until the user changes something: then it says again
/// what Enter does, and with which permissions.
#[test]
fn a_problem_is_told_until_something_changes() {
    let found = found(&["claude"], &["claude"]);
    let told = |view: &NewSessionState| view.model(&found, true).problem;
    let failed = || {
        let mut view = view("fix the login");
        view.problem = Some(Problem::Agent);
        view
    };
    assert_eq!(told(&failed()), Some(Problem::Agent));
    let mut view = failed();
    view.set_permissions(Permissions::Full);
    assert_eq!((told(&view), view.permissions), (None, Permissions::Full));
    let mut view = failed();
    view.on_prompt_edited();
    assert_eq!(told(&view), None);
}
