use std::path::Path;

use super::*;
use crate::test_support;

/// A chat running in the worktree of the workspace `within`.
fn chat_in(within: &str) -> Space {
    serde_json::from_value(serde_json::json!({
        "id": "chat",
        "name": "talk",
        "repository_id": "repo",
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {
            "kind": "worktree",
            "workspace": {"id": within, "name": within, "branch": within},
            "path": "/work",
        },
        "kind": "chat",
        "started_at": 1,
    }))
    .unwrap()
}

#[test]
fn a_hand_over_of_some_spaces_takes_the_chats_in_their_worktrees() {
    let workspace =
        |id| test_support::space(&test_support::workspace(id, "repo", id, Path::new("/w")));
    let (fix, other) = (workspace("fix"), workspace("other"));
    let handing = Handing([fix.id.clone()].into());
    assert!(handing.takes(&fix) && handing.takes(&chat_in("fix")));
    assert!(!handing.takes(&other) && !handing.takes(&chat_in("other")));
}
