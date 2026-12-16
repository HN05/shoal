use super::*;

fn listed(kind: &str, here: bool, space: Option<&str>) -> MachineEntry {
    serde_json::from_value(serde_json::json!({
        "machine": {"id": "fedora", "name": "fedora"},
        "here": here,
        "entry": {
            "id": "entry",
            "kind": kind,
            "repository_id": "repo",
            "name": "ui",
            "agent": "claude",
            "issue_title": null,
            "state": "queued",
            "position": 1,
            "created_at": 0,
            "space_id": space,
        },
    }))
    .unwrap()
}

#[test]
fn launches_and_restores_offer_a_session_to_attach_on_any_machine_with_their_space() {
    assert!(offered(&listed("launch", true, None)));
    assert!(offered(&listed("restore", true, Some("ui"))));
    assert!(offered(&listed("launch", false, Some("ui"))));
    assert!(offered(&listed("restore", false, Some("ui"))));
    // Another machine's start is followed through the machine of its space.
    assert!(!offered(&listed("launch", false, None)));
    assert!(!offered(&listed("job", true, None)));
    assert!(!offered(&listed("command", false, Some("ui"))));
}

#[test]
fn attaching_is_refused_without_a_session_or_another_machine_s_space() {
    require_session(&listed("restore", true, Some("ui"))).unwrap();
    require_session(&listed("launch", false, Some("ui"))).unwrap();
    let spaceless = require_session(&listed("launch", false, None));
    let error = spaceless.unwrap_err().to_string();
    assert!(error.contains("on machine fedora has no space"), "{error}");
    let sessionless = require_session(&listed("job", true, None));
    let error = sessionless.unwrap_err().to_string();
    assert!(error.contains("starts no agent session"), "{error}");
}
