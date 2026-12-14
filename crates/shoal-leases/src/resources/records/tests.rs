use super::{StoredLease, StoredPool};

pub(super) fn pools() -> Vec<StoredPool> {
    let pools = serde_json::json!([
        {
            "scope": "global", "name": "devices", "capacity": 2,
            "reason": "Builds share the devices",
            "resources": {
                "phone": {"requires_approval": true, "approval_lifetime": "workspace",
                    "kind": "rwlock", "repo": "app", "capacity": 1, "reason": "A phone"},
                "tablet": {},
            },
        },
        {
            "scope": "repo/repo", "name": "checkouts", "capacity": 1,
            "resources": {"app": {"kind": "repo", "repo": "app"}},
        },
    ]);
    serde_json::from_value(pools).unwrap()
}

/// Leases as their records keep them, which take every part of their shape.
pub(super) fn leases() -> Vec<StoredLease> {
    let leases = serde_json::json!([
        {
            "id": "lease-0", "workspace_id": "work", "scope": "global", "pool": "devices",
            "name": "default", "mode": "write", "acquirer": {"kind": "user"},
            "resource": "phone", "reason": "Test on a device", "created_at": 5,
        },
        {
            "id": "lease-1", "workspace_id": "work", "scope": "global", "pool": "devices",
            "name": "ci", "mode": "permit", "acquirer": {"kind": "agent", "space_id": "work"},
            "resource": "tablet", "created_at": 5,
        },
        {
            "id": "lease-2", "workspace_id": "work", "scope": "repo/repo", "pool": "checkouts",
            "name": "default", "mode": "permit",
            "acquirer": {"kind": "demo", "execution_id": "run-0"},
            "resource": "app", "created_at": 5,
            "repository": {"id": "repo", "path": "/checkouts/app"},
        },
        {
            "id": "lease-3", "workspace_id": "work", "scope": "global", "pool": "devices",
            "name": "reader", "mode": "read", "acquirer": {"kind": "user"},
            "resource": "phone", "created_at": 6,
        },
    ]);
    serde_json::from_value(leases).unwrap()
}
