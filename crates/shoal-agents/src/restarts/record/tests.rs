use serde_json::json;
use shoal_protocol::config::permissions::PermissionKey;
use shoal_protocol::test_support::permission_narrowings;

use crate::agent_operations::AgentOperation;

/// Restarts as their operations keep them, which take every part of their
/// shape: changes that set each narrowing, one that drops every key, one
/// that a space asked for, one begun again that waits for the stopped
/// agent's processes, and ones a new wrapper starts.
pub(crate) fn samples() -> Vec<AgentOperation> {
    let changes = permission_narrowings()
        .into_iter()
        .map(|set| json!({"set": set}));
    let dropped = json!({"dropped": PermissionKey::ALL});
    let restarts = std::iter::once(json!({
        "wait": true, "in_place": true, "sequential": true, "change": dropped,
    }))
    .chain(changes.map(|change| json!({"change": change})))
    .chain([json!({"change": {}}), json!({})]);
    let records = (restarts.enumerate())
        .map(|(at, restart)| json!({"execution": format!("run-{at}"), "restart": restart}))
        .chain([
            json!({"execution": "run-asked", "asked_by": "asker", "restart": {}}),
            json!({"execution": "run-waits", "restart": {}, "waits": "PID 7 survives", "attempt": 2}),
            json!({"execution": "run-handed", "restart": {}, "renewal": {"agent": "claude"}}),
            json!({"execution": "run-renewed", "restart": {}, "renewal": {
                "agent": "codex", "earlier": ["run-first"], "entry": "entry-1",
            }}),
        ]);
    records
        .map(|record| serde_json::from_value(record).unwrap())
        .collect()
}
