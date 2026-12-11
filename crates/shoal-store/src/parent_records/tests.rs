use super::*;

/// Links as their records keep them: to a parent here, and to parents
/// elsewhere in each shape the hub lists them.
pub(super) fn links() -> Vec<ParentLink> {
    serde_json::from_value(serde_json::json!([
        {"space_id": "space-0", "parent_id": "parent"},
        {"space_id": "space-1", "parent_id": "away", "elsewhere": {"name": "Plan the release"}},
        {"space_id": "space-2", "parent_id": "away",
            "elsewhere": {"name": "Fix login", "worktree": {"branch": "fix-login"}}},
        {"space_id": "space-3", "parent_id": "away",
            "elsewhere": {"name": "Review a commit", "worktree": {}}},
    ]))
    .unwrap()
}
