use super::*;

/// The removal record of the chat `id`, with a launch another machine
/// carried with it when `launching`.
fn removed(id: &str, launching: bool) -> RemovedSpace {
    let mut record = serde_json::json!({
        "workspace_id": id, "repository_id": null, "name": id,
        "links": {"issues": [], "prs": [], "opened": [], "related": []},
        "cause": "manual", "removed_at": 0, "expires_at": 0, "chat": {"mode": "chat"},
    });
    if launching {
        record["launch"] = serde_json::json!({"launch": {"agent": "codex", "prompt": "Fix it"}});
    }
    serde_json::from_value(record).unwrap()
}

/// A space whose only saved work is a carried launch has the agent
/// `--focus` resumes.
#[test]
fn focus_resumes_the_launch_a_space_carried() {
    ensure_one_agent(&[removed("carried", true), removed("bare", false)]).unwrap();
    ensure_one_agent(&[removed("bare", false)]).unwrap_err();
}
