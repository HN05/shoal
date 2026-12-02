use super::{StoredDefinition, StoredLease};
use shoal_protocol::time::UnixTime;

/// Pool definitions as their rows keep them, which take every part of their
/// shape.
pub(super) fn definitions() -> Vec<StoredDefinition> {
    let definitions = serde_json::json!([
        {
            "capacity": 2, "reason": "Builds share the devices",
            "resources": {
                "phone": {"requires_approval": true, "approval_lifetime": "workspace",
                    "kind": "rwlock", "repo": "app", "capacity": 1, "reason": "A phone"},
                "tablet": {},
            },
        },
        {"capacity": 1, "reason": null, "resources": {"main-broken": {"kind": "semaphore"}}},
        {"capacity": 1, "reason": null, "resources": {"checkout": {"kind": "repo"}}},
    ]);
    serde_json::from_value(definitions).unwrap()
}

/// Leases as their rows keep them.
pub(super) fn leases() -> Vec<StoredLease> {
    vec![
        StoredLease {
            resource: "phone".into(),
            reason: Some("Test on a device".into()),
            created_at: UnixTime::from_seconds(5),
        },
        StoredLease {
            resource: "main-broken".into(),
            reason: None,
            created_at: UnixTime::from_seconds(5),
        },
    ]
}
