use std::path::Path;

use shoal_protocol::test_support;

use super::*;

fn workspace(agent: Option<&str>) -> Target {
    let mut workspace = test_support::workspace("w", "repo", "topic", Path::new("/w"));
    workspace.number = SpaceNumber::new(62);
    workspace.agent = agent.map(Agent::from);
    Target::Workspace(Box::new(Inspection {
        workspace,
        completion: None,
        executions: Vec::new(),
        places: Vec::new(),
        issues: Vec::new(),
        pr_cleanup: None,
        ports: Vec::new(),
        resources: Vec::new(),
        simulators: Vec::new(),
        machine: None,
    }))
}

fn settings() -> Effective {
    let config = crate::config::Config::from_toml("").unwrap();
    config.resolve(&Default::default()).unwrap()
}

fn chat(agent: Option<&str>) -> Target {
    let mut chat = test_support::chat("c", None, "chat", Path::new("/root"));
    chat.number = SpaceNumber::new(7);
    chat.agent = agent.map(Agent::from);
    Target::Chat(Box::new(chat))
}

#[test]
fn a_workspace_without_an_agent_names_the_start_that_gives_it_one() {
    let refusal = workspace(None).without_sessions(&settings());

    assert!(
        refusal.contains("has no agent; shoal start --in s62 starts one"),
        "{refusal}"
    );
}

#[test]
fn a_workspace_whose_agent_shows_no_session_says_so_and_offers_no_start() {
    let refusal = workspace(Some("claude")).without_sessions(&settings());

    assert!(refusal.contains("agent has no session"), "{refusal}");
    assert!(!refusal.contains("shoal start"), "{refusal}");
}

#[test]
fn a_chat_says_where_its_agent_runs_or_that_it_has_none() {
    let refusal = |agent| chat(agent).without_sessions(&settings());

    let none = refusal(None);
    assert!(none.ends_with("has no agent"), "{none}");
    let app = refusal(Some("happy-claude"));
    assert!(app.contains("runs in the Happy app"), "{app}");
    let terminal = refusal(Some("claude"));
    assert!(
        terminal.contains("the terminal that started it"),
        "{terminal}"
    );
    let acp = refusal(Some("opencode"));
    assert!(acp.contains("runs over ACP"), "{acp}");
}

#[tokio::test]
async fn an_attach_that_names_a_session_shows_no_conversation() {
    let temp = tempfile::tempdir().unwrap();
    // No daemon listens there: a named session decides without asking one.
    let paths = CommandPaths::new(crate::paths::Paths::for_test(temp.path()), None);

    let shows = chat(Some("opencode"))
        .shows_conversation(&paths, Some("shoal-7"))
        .await;

    assert!(matches!(shows, Ok(false)), "{shows:?}");
}
