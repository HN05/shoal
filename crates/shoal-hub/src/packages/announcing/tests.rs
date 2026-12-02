use std::path::Path;

use super::*;

fn id(id: &str) -> SpaceId {
    SpaceId::from(id.to_owned())
}

#[test]
fn a_machine_that_keeps_packages_current_names_those_that_lag() {
    let behind = UnixTime::from_seconds(100);
    let unsent = HashMap::from([(id("fix"), behind)]);
    let ids = [id("fix"), id("plan")];
    let lagging = Lagging {
        space: id("fix"),
        since: Some(behind),
    };
    assert_eq!(lags(ids.iter(), Some(&unsent)), [lagging]);
}

#[test]
fn a_machine_that_keeps_none_current_names_every_space_by_an_unknown_lag() {
    let ids = [id("fix"), id("plan")];
    let unknown = |space| Lagging {
        space: id(space),
        since: None,
    };
    assert_eq!(lags(ids.iter(), None), [unknown("fix"), unknown("plan")]);
}

#[test]
fn a_space_has_work_while_its_agent_works_is_queued_or_worked_before_a_stop() {
    let space = |id: &str, state: &str| -> Space {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "repository_id": "repo", "kind": "chat",
            "space_state": {"presence": {"state": "ready"}, "agent": {"state": "running", "turn": state}, "work": {"blocked": false}, "retention": []},
            "workdir": {
                "kind": "worktree",
                "workspace": {"id": "fix", "name": "fix", "branch": "fix"},
                "path": "/work",
            },
            "started_at": 1, "agent_state": {"state": state, "since": 1},
        }))
        .unwrap()
    };
    let queued = HashSet::from([id("queued")]);
    let busy = HashSet::from([id("stopped")]);
    assert!(has_work(&space("working", "working"), &queued, &busy));
    assert!(has_work(&space("queued", "idle"), &queued, &busy));
    assert!(has_work(&space("stopped", "idle"), &queued, &busy));
    assert!(!has_work(&space("idle", "idle"), &queued, &busy));
}

/// A chat named `id` in the worktree of the workspace `within`.
fn chat_in(id: &str, within: &str) -> Space {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "repository_id": "repo", "kind": "chat",
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {
            "kind": "worktree",
            "workspace": {"id": within, "name": within, "branch": within},
            "path": "/work",
        },
        "started_at": 1,
    }))
    .unwrap()
}

#[test]
fn a_workspace_with_work_takes_its_chats_and_a_chat_with_work_its_workspace() {
    let workspace = |id: &str| -> Space {
        let workspace = shoal_protocol::test_support::workspace(id, "repo", id, Path::new("/w"));
        shoal_protocol::test_support::space(&workspace)
    };
    let spaces = [
        workspace("fix"),
        chat_in("fix-chat", "fix"),
        workspace("plan"),
        chat_in("plan-chat", "plan"),
        workspace("idle"),
        chat_in("idle-chat", "idle"),
    ];
    let going = together(&spaces, [id("fix"), id("plan-chat")].into());
    let expected = ["fix", "fix-chat", "plan", "plan-chat"].map(id);
    assert_eq!(going, HashSet::from(expected));
}

#[test]
fn a_shutdown_leaves_out_a_chat_whose_workspace_a_hand_over_sent() {
    let gone = HashSet::from([id("fix")]);
    assert!(went(&chat_in("fix-chat", "fix"), &gone));
    assert!(!went(&chat_in("plan-chat", "plan"), &gone));
}
