use super::*;

/// An entry of `kind` waiting on this machine when `here`, else on fedora.
fn listed(kind: &str, here: bool) -> MachineEntry {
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
            "space_id": null,
        },
    }))
    .unwrap()
}

fn selected(listed: MachineEntry) -> Selected {
    Selected {
        id: "entry".into(),
        machine: None,
        listed: Some(listed),
    }
}

#[test]
fn only_this_machine_s_launches_and_restores_offer_a_session_to_attach() {
    assert!(offered(&listed("launch", true)));
    assert!(offered(&listed("restore", true)));
    assert!(!offered(&listed("job", true)));
    assert!(!offered(&listed("command", true)));
    assert!(!offered(&listed("launch", false)));
}

#[test]
fn attaching_is_refused_to_another_machine_s_entry_and_to_one_without_a_session() {
    require_session(&selected(listed("restore", true))).unwrap();
    let elsewhere = require_session(&selected(listed("launch", false)));
    let error = elsewhere.unwrap_err().to_string();
    assert!(error.contains("waits on machine fedora"), "{error}");
    let sessionless = require_session(&selected(listed("job", true)));
    let error = sessionless.unwrap_err().to_string();
    assert!(error.contains("starts no agent session"), "{error}");
    // What names no listed entry is left for the daemon to refuse.
    let unlisted = Selected {
        id: "gone".into(),
        machine: None,
        listed: None,
    };
    require_session(&unlisted).unwrap();
}
