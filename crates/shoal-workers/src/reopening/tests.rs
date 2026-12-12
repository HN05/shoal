use super::*;

/// The removal record of a chat that kept a last session, and `launch`,
/// a launch it kept.
fn removed(launch: Option<serde_json::Value>) -> RemovedSpace {
    let mut record = serde_json::json!({
        "workspace_id": "talk", "repository_id": null, "name": "talk",
        "links": {"issues": [], "prs": [], "opened": [], "related": []},
        "last_sessions": [{"execution": "e1", "agent": "claude", "mode": "chat"}],
        "parent": shoal_protocol::model::SpaceRef::root(),
        "cause": "manual", "removed_at": 0, "expires_at": 0, "mode": "chat",
    });
    if let Some(launch) = launch {
        record["launch"] = launch;
    }
    serde_json::from_value(record).unwrap()
}

/// A carried launch is a new agent, which takes the place of the older
/// session the space kept, so only one agent starts there.
#[test]
fn a_carried_launch_resumes_in_place_of_older_sessions() {
    let launch = serde_json::json!({"launch": {"agent": "codex", "prompt": "Fix it"}});
    assert_eq!(resumed(&removed(Some(launch))), Resumed::CarriedLaunch);
    assert_eq!(resumed(&removed(None)), Resumed::SavedAgents);
}

#[test]
fn a_carried_launch_counts_as_saved_work() {
    let launch = serde_json::json!({"launch": {"agent": "codex", "prompt": "Fix it"}});
    let mut launching = removed(Some(launch));
    launching.last_sessions.clear();
    assert!(saves_agents(&launching));
    let mut nothing = removed(None);
    nothing.last_sessions.clear();
    assert!(!saves_agents(&nothing));
}

/// A launch kept failed waits for `shoal resume`, and the older session
/// stays behind it rather than starting in its place.
#[test]
fn a_launch_kept_failed_resumes_nothing() {
    let launch = serde_json::json!({"launch": {"agent": "codex", "prompt": "Fix it"},
        "failed": "it was to run in its caller's terminal"});
    assert_eq!(resumed(&removed(Some(launch))), Resumed::Nothing);
}
