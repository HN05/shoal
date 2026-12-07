use super::*;

/// Pairs' checks as their records keep them.
pub(super) fn checks() -> Vec<StoredCheck> {
    let checks = serde_json::json!([{
        "workspace_id": "work-0", "other_id": "other",
        "head": "a".repeat(40), "other_head": "b".repeat(40),
        "branch": "topic", "sensitive": "digest",
    }]);
    serde_json::from_value(checks).unwrap()
}
