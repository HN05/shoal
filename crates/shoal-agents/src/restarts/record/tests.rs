use serde_json::json;
use shoal_protocol::config::permissions::PermissionKey;
use shoal_protocol::test_support::permission_narrowings;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_store::operation_kinds::StoredOperation;

use crate::agent_operations::{AgentOperation, AgentOperationKind};
use crate::restarts::steps::RestartState;

/// Restarts as their operations keep them, one for each record, on a space
/// of their own and in the state the migration sample gives them: the
/// first, which a claim carries out, and the one that waits for the stopped
/// agent's processes begun, those a new wrapper starts renewing, and the
/// rest waiting.
pub(crate) fn operations() -> Vec<StoredOperation<SpaceId, AgentOperationKind, AgentOperation>> {
    let begun_at = UnixTime::from_seconds(1_796_480_545);
    (samples().into_iter().zip(1..))
        .map(|(record, id)| {
            let state = match &record {
                AgentOperation::Restart(restart) if restart.renewal.is_some() => {
                    RestartState::Renewing
                }
                AgentOperation::Restart(restart) if id == 1 || restart.waits.is_some() => {
                    RestartState::Begun
                }
                AgentOperation::Restart(_) => RestartState::Waiting,
            };
            let space = SpaceId::from(format!("space-{}", id - 1));
            let operation = StoredOperation::new(id, space, record.kind(), state, record, begun_at);
            match id {
                1 => operation.claimed_by(7),
                _ => operation,
            }
        })
        .collect()
}

/// Restarts as their operations keep them, which take every part of their
/// shape: changes that set each narrowing, one that drops every key, one
/// that a space asked for, one begun again that waits for the stopped
/// agent's processes, and ones a new wrapper starts.
fn samples() -> Vec<AgentOperation> {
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
            json!({"execution": "run-waits", "restart": {}, "waits": "PID 7 survives", "attempt": 2, "carried_out": true}),
            json!({"execution": "run-handed", "restart": {}, "renewal": {"agent": "claude"}}),
            json!({"execution": "run-renewed", "restart": {}, "renewal": {
                "agent": "codex", "earlier": ["run-first"], "entry": "entry-1",
            }}),
        ]);
    records
        .map(|record| serde_json::from_value(record).unwrap())
        .collect()
}
