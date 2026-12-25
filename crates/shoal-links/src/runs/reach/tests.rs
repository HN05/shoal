use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::directory::{Directory, Listed};

use super::workspaces_on_branch;

fn workspace(id: &str, origin: &str, branch: &str) -> Listed {
    serde_json::from_value(serde_json::json!({
        "machine": "fedora", "id": id, "number": 27, "name": id, "status": "working",
        "parent": SpaceId::ROOT, "reported_at": 0,
        "worktree": {"branch": branch},
        "repository": {"origin": origin, "name": "shoal"},
    }))
    .unwrap()
}

#[test]
fn another_machines_workspace_matches_by_origin_and_branch() {
    let directory = Directory {
        spaces: vec![
            workspace("same", "remote:forge/team/shoal", "topic"),
            workspace("other-branch", "remote:forge/team/shoal", "other"),
            workspace("other-origin", "remote:forge/team/fork", "topic"),
        ],
        ..Default::default()
    };
    let origin = shoal_protocol::repository::OriginKey::stored("remote:forge/team/shoal");
    let found: Vec<_> = workspaces_on_branch(&directory, &origin, "topic").collect();
    assert_eq!(found, [&SpaceId::from("same".to_owned())]);
}
