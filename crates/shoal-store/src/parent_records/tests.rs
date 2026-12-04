use super::*;

pub(super) fn parents() -> Vec<StoredParent> {
    serde_json::from_value(serde_json::json!([
        {},
        {"elsewhere": {"name": "Plan the release"}},
        {"elsewhere": {"name": "Fix login", "worktree": {"branch": "fix-login"}}},
        {"elsewhere": {"name": "Review a commit", "worktree": {}}},
    ]))
    .unwrap()
}
