use std::path::Path;

use serde_json::json;
use shoal_protocol::{removal::RemovalChecked, test_support};

use super::removal_of;

fn checked(state: &str, running_commands: usize) -> RemovalChecked {
    let mut workspace = serde_json::to_value(test_support::workspace(
        "w1",
        "repo",
        "fix",
        Path::new("/work/fix"),
    ))
    .unwrap();
    workspace["state"] = json!(state);
    let space = test_support::space(&serde_json::from_value(workspace.clone()).unwrap());
    let check = json!({
        "space": space,
        "worktree": {
            "workspace": workspace, "running_commands": running_commands, "processes": [],
            "dirty": false, "unpushed_commits": 0, "branch": "fix",
            "matches_default_branch": false,
        },
    });
    RemovalChecked::Space(serde_json::from_value(check).unwrap())
}

#[test]
fn a_workspace_another_operation_holds_is_not_offered_for_removal() {
    let space = "w1".into();
    let ready = removal_of(checked("ready", 0), &space).unwrap();
    assert_eq!((ready.space, ready.pooled), ("w1".into(), false));

    let moving = removal_of(checked("removing", 0), &space).unwrap_err();
    assert!(
        moving.to_string().contains("wait for that operation"),
        "{moving:#}"
    );
    let setting_up = removal_of(checked("preparing", 1), &space);
    assert!(setting_up.is_err(), "{setting_up:?}");
    let never_set_up = removal_of(checked("preparing", 0), &space);
    assert!(never_set_up.is_ok(), "{never_set_up:?}");
}
