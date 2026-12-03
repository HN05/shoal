use super::*;

pub(super) fn spaces() -> Vec<StoredSpace> {
    serde_json::from_value(serde_json::json!([
        {"name": "user", "mode": "root", "created_at": 0, "hidden": true},
        {"name": "system", "mode": "system", "created_at": 0, "hidden": true},
        {"name": "Fix login", "mode": "worker", "created_at": 1},
        {"name": "space-1", "created_at": 2},
    ]))
    .unwrap()
}
