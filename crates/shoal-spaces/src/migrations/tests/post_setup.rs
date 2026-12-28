use anyhow::Result;
use serde_json::json;
use shoal_store::{Key, operation_kinds, test_support::schemas::SourceRecords};

use crate::migrations::post_setup::{interrupted, waiting};

#[test]
fn an_awaited_preparation_reports_its_end_whether_waiting_or_interrupted() -> Result<()> {
    let blockers = vec![
        json!({"kind": "setup", "target": "reviewer"}),
        json!({"kind": "space", "target": "other"}),
    ];
    let steps = json!({"setup": true, "post_setup": false});
    let mut plan = json!({"workspace_id": "reviewer", "steps": steps, "for_agent": true});
    let plans = vec![
        plan.clone(),
        json!({"workspace_id": "other", "steps": steps, "for_agent": true}),
        json!({"workspace_id": "reviewer", "steps": steps}),
    ];
    let mut operation = json!({"id": 1, "kind": "preparation", "subject": "reviewer",
        "state": "creating", "record": {"steps": steps, "worker": "old/1"}});
    let operations = vec![
        operation.clone(),
        json!({"id": 2, "kind": "preparation", "subject": "other", "record": {"steps": steps}}),
        json!({"id": 3, "kind": "preparation", "subject": "reviewer",
            "record": {"steps": steps, "worktree": "held"}}),
    ];
    let records = SourceRecords::new(&[
        ("agent_queue_blockers", blockers),
        ("waiting_preparations", plans),
        ("space_operations", operations),
    ])?;
    plan["steps"]["post_setup"] = true.into();
    operation["record"]["steps"]["post_setup"] = true.into();
    assert_eq!(waiting(&records.sources())?, [(Key::new("reviewer"), plan)]);
    assert_eq!(
        interrupted(&records.sources())?,
        [(operation_kinds::key(1.into()), operation)]
    );
    Ok(())
}
