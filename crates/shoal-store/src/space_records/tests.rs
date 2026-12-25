use super::*;

pub(super) fn spaces() -> Vec<StoredSpace> {
    serde_json::from_value(serde_json::json!([
        {"name": "user", "mode": "root", "created_at": 0, "hidden": true},
        {"name": "system", "mode": "system", "created_at": 0, "hidden": true},
        {"name": "Fix login", "mode": "worker", "created_at": 1, "labels": ["ios"], "agent_started": true},
        {"name": "space-1", "created_at": 2},
        {"name": "space-2", "created_at": 3, "previous_directory": {"worktree": "w12"}},
        {"name": "space-3", "created_at": 4, "previous_directory": "checkout"},
    ]))
    .unwrap()
}

pub(super) fn space_rows() -> Vec<SpaceRow> {
    serde_json::from_value(serde_json::json!([
        {"id": "00000000-0000-0000-0000-000000000000", "number": 0,
            "name": "user", "mode": "root", "created_at": 0, "hidden": true},
        {"id": "00000000-0000-0000-0000-000000000001",
            "name": "system", "mode": "system", "created_at": 0, "hidden": true},
        {"id": "work", "repository_id": "repo", "number": 1, "name": "Fix login",
            "mode": "worker", "created_at": 1, "worktree": "work",
            "labels": ["ios"], "agent_started": true},
        {"id": "chat", "repository_id": "repo", "number": 2, "name": "plan",
            "mode": "chat", "created_at": 2,
            "narrowing": {"push": "deny"}, "disposable": true},
        {"id": "loose", "number": 3, "name": "notes", "created_at": 3, "root_dir": "/notes"},
        {"id": "seed", "repository_id": "repo", "number": 4, "name": "seed build",
            "created_at": 4, "hidden": true, "task": "seed_build"},
        {"id": "job", "repository_id": "repo", "number": 5, "name": "CI job",
            "created_at": 5, "hidden": true, "task": "ci_job"},
        {"id": "moved", "repository_id": "repo", "number": 6, "name": "moved",
            "created_at": 6, "previous_directory": {"worktree": "work"}},
        {"id": "back", "repository_id": "repo", "number": 7, "name": "back",
            "created_at": 7, "previous_directory": "checkout"},
    ]))
    .unwrap()
}

#[test]
fn every_state_starts_with_the_built_in_spaces() {
    use crate::kinds::Kind;
    let state = crate::State::empty(&[SpaceKind::info()]);
    let ids: Vec<_> = (state.all::<SpaceKind>())
        .map(|space| space.id.as_str())
        .collect();
    assert_eq!(ids, SpaceId::BUILT_IN);
}
