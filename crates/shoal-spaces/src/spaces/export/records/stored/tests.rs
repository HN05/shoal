use serde_json::json;

use super::*;

/// Destinations as their rows keep them, which take every part of their
/// shape.
pub(super) fn destinations() -> Vec<StoredDestination> {
    serde_json::from_value(json!([
        {"host": "far", "shoal": "/opt/shoal/bin/shoal", "resume": true},
        {"host": "user@near", "resume": false},
        {"machine": "laptop", "resume": true},
        {"path": "/backups/space.shoal"},
        {},
    ]))
    .unwrap()
}

pub(super) fn carrying() -> Vec<StoredCarrying> {
    serde_json::from_value(json!(["subtree", {"selected": ["child", "grandchild"]}])).unwrap()
}

pub(super) fn unsaved() -> Vec<StoredUnsaved> {
    serde_json::from_value(json!([
        {"confirmed": {"files": true, "detached_head": "a".repeat(40), "files_restorable": true,
            "children": ["child"]}},
        {"confirmed": {"files": false, "detached_head": null, "files_restorable": false}},
        "all",
    ]))
    .unwrap()
}
