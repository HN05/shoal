use std::collections::BTreeMap;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::WorkspaceState;

/// The states moves record, which take every state a workspace returns to.
pub(super) fn states() -> Vec<BTreeMap<SpaceId, WorkspaceState>> {
    let states = serde_json::json!([
        {"ready": "ready", "failed": "failed", "preparing": "preparing"},
        {"stopping": "stopping", "removing": "removing", "reconciling": "reconciling"},
        {"restoring": "restoring", "updating": "updating"},
        {},
    ]);
    serde_json::from_value(states).unwrap()
}
