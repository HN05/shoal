use serde_json::json;
use shoal_protocol::config::permissions::PermissionKey;
use shoal_protocol::test_support::permission_narrowings;

use super::StoredRestart;

/// Restarts as their rows keep them, which take every part of their shape:
/// changes that set each narrowing, and one that drops every key.
pub(super) fn restarts() -> Vec<StoredRestart> {
    let changes = permission_narrowings()
        .into_iter()
        .map(|set| json!({"set": set}));
    let dropped = json!({"dropped": PermissionKey::ALL});
    let restarts = std::iter::once(json!({
        "wait": true, "in_place": true, "sequential": true, "change": dropped,
    }))
    .chain(changes.map(|change| json!({"change": change})))
    .chain([json!({"change": {}}), json!({})]);
    restarts
        .map(|restart| serde_json::from_value(restart).unwrap())
        .collect()
}
