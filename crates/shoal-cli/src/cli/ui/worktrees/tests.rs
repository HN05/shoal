use super::*;
use crate::{model::Workspace, state::WorkspaceState};
use shoal_protocol::model::Space;

/// A space named `name` with `accesses`, each to the worktree of that ID.
fn space(name: &str, accesses: &[&str]) -> Space {
    let mut space = Space::from(Workspace::new_record(
        "repository".into(),
        name.into(),
        name.into(),
        crate::model::Head::Branch(name.into()),
        WorkspaceState::Ready,
    ));
    space.accesses = (accesses.iter())
        .map(|worktree| {
            serde_json::from_value(serde_json::json!({
                "worktree": {"id": worktree, "number": 1, "path": "/w"},
                "access": "write",
                "hold": true,
            }))
            .unwrap()
        })
        .collect();
    space
}

#[test]
fn the_picker_offers_each_accessed_worktree_once_a_held_one_among_them() {
    // `held` lost its worker; only holders reach it.
    let spaces = [space("worker", &["own"]), space("holder", &["held", "own"])];

    let offered: Vec<&str> = (accessed_worktrees(&spaces).into_iter())
        .map(|access| access.worktree.id.as_str())
        .collect();

    assert_eq!(offered, ["own", "held"]);
}
