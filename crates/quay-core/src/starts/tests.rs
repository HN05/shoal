use shoal_protocol::{agent::Agent, config::modes::ModeName, launches::settling::ModeOption};

use super::{StartChoices, takes_branch};
use crate::fixtures::start_choices;

#[test]
fn a_start_takes_the_usual_mode_until_an_offered_one_is_picked() {
    let choices = start_choices(&["claude"], None);
    let named = |picked: Option<&str>| {
        let picked = picked.map(ModeName::from);
        let mode = choices.mode(picked.as_ref());
        mode.map(|mode| mode.name.to_string())
    };
    assert_eq!(named(None).as_deref(), Some("worker"));
    assert_eq!(named(Some("plan")).as_deref(), Some("plan"));
    assert_eq!(named(Some("audit")).as_deref(), Some("worker"));
}

#[test]
fn a_start_runs_the_picked_agent_else_the_default_else_the_first_installed() {
    let run = |choices: &StartChoices, picked: Option<&str>| {
        let picked: Option<Agent> = picked.map(|name| name.parse().unwrap());
        choices.agent(picked.as_ref()).map(ToString::to_string)
    };
    let with_default = start_choices(&["claude", "codex"], Some("codex"));
    assert_eq!(run(&with_default, None).as_deref(), Some("codex"));
    assert_eq!(
        run(&with_default, Some("claude")).as_deref(),
        Some("claude")
    );
    assert_eq!(run(&with_default, Some("gemini")).as_deref(), Some("codex"));
    let without_default = start_choices(&["claude", "codex"], None);
    assert_eq!(run(&without_default, None).as_deref(), Some("claude"));
    assert_eq!(run(&start_choices(&[], None), None), None);
}

#[test]
fn a_default_agent_the_search_path_lacks_is_still_offered() {
    let choices = start_choices(&["claude"], Some("codex"));
    let offered: Vec<_> = choices.agents().into_iter().map(Agent::name).collect();
    assert_eq!(offered, ["claude", "codex"]);
}

#[test]
fn only_a_mode_whose_workspace_opens_on_a_branch_takes_one() {
    let mode = |worktree, branch| ModeOption {
        name: "audit".into(),
        worktree,
        branch,
        repository: true,
    };
    assert!(takes_branch(None));
    assert!(takes_branch(Some(&mode(true, true))));
    assert!(!takes_branch(Some(&mode(true, false))));
    assert!(!takes_branch(Some(&mode(false, false))));
}
