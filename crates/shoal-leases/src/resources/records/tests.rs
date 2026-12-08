use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::resources::ResourceConfig;
use shoal_protocol::time::UnixTime;

use super::{StoredLease, StoredPool};

shoal_store::stored_record! {
    /// What core's resource_pools table keeps of a pool's definition. No
    /// code reads it since the pools moved into records: core keeps the
    /// table, which the leases' migration reads, until the floor passes
    /// that migration.
    DefinitionRecord(StoredDefinition) in resource_pools.definition;
    samples = definitions();
}

shoal_store::stored_record! {
    /// What core's resource_leases table keeps of a lease beside its
    /// columns, unread as its pools are.
    LeaseRecord(LeaseColumns) in resource_leases.record;
    samples = lease_columns();
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StoredDefinition {
    capacity: u32,
    reason: Option<String>,
    resources: BTreeMap<String, ResourceConfig>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct LeaseColumns {
    resource: String,
    reason: Option<String>,
    created_at: UnixTime,
}

/// Pool definitions as core's rows keep them, which take every part of
/// their shape.
fn definitions() -> Vec<StoredDefinition> {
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

/// Leases as core's rows keep them.
fn lease_columns() -> Vec<LeaseColumns> {
    vec![
        LeaseColumns {
            resource: "phone".into(),
            reason: Some("Test on a device".into()),
            created_at: UnixTime::from_seconds(5),
        },
        LeaseColumns {
            resource: "main-broken".into(),
            reason: None,
            created_at: UnixTime::from_seconds(5),
        },
    ]
}

/// Pools as their records keep them, which take every part of their shape.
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
