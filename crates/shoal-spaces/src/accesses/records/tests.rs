use super::*;

/// Accesses as their records keep them: a space's own worktree, which it
/// writes and holds, and a space that reads it.
pub(super) fn accesses() -> Vec<StoredAccess> {
    let accesses = serde_json::json!([
        {"space_id": "work", "worktree_id": "work", "access": "write", "hold": true},
        {"space_id": "chat", "worktree_id": "work", "access": "read"},
    ]);
    serde_json::from_value(accesses).unwrap()
}
