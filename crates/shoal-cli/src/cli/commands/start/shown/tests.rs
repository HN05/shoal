use super::runs_in_app;
use crate::agent::Agent;

#[test]
fn only_an_agent_an_app_runs_leaves_nothing_to_attach() {
    let (happy, claude) = (Agent::from("happy-claude"), Agent::from("claude"));
    assert!(runs_in_app((None, Some(&happy))));
    assert!(!runs_in_app((None, Some(&claude))));
    assert!(!runs_in_app((None, None)));
}

#[test]
fn the_queued_agent_decides_over_the_one_a_workspace_had() {
    let (happy, claude) = (Agent::from("happy-claude"), Agent::from("claude"));
    assert!(runs_in_app((Some(&happy), Some(&claude))));
    assert!(runs_in_app((Some(&happy), None)));
    assert!(!runs_in_app((Some(&claude), Some(&happy))));
}
