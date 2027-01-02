use serde_json::json;
use shoal_protocol::config::permissions::PermissionKey;
use shoal_protocol::test_support::permission_narrowings;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_store::operation_kinds::StoredOperation;

use crate::agent_operations::{AgentOperation, AgentOperationKind};
use crate::restarts::steps::RestartState;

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
            json!({"execution": "run-waits", "restart": {}, "waits": "PID 7 survives", "attempt": 2}),
            json!({"execution": "run-handed", "restart": {}, "renewal": {"agent": "claude"}}),
            json!({"execution": "run-renewed", "restart": {}, "renewal": {
                "agent": "codex", "earlier": ["run-first"], "entry": "entry-1",
            }}),
            json!({"execution": "run-fresh", "restart": {
                "wait": true, "fresh": true, "prompt": "Check disk usage",
            }}),
        ]);
    records
        .map(|record| serde_json::from_value(record).unwrap())
        .collect()
}

/// A daemon from before restarts waited for the turn recorded `wait` only when
/// the request asked for it.
#[test]
fn a_restart_an_earlier_release_recorded_keeps_its_timing() {
    let restart = |stored| {
        let AgentOperation::Restart(record) =
            serde_json::from_value(json!({"execution": "run", "restart": stored})).unwrap();
        crate::model::AgentRestart::from(record.restart)
    };
    assert!(!restart(json!({"wait": true})).now);
    assert!(restart(json!({})).now);
}
