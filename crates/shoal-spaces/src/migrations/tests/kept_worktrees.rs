use anyhow::Result;
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;
use shoal_store::test_support::schemas::SourceRecords;

use crate::migrations::kept_worktrees::derive;

fn derived(holds: Vec<Value>, accesses: Vec<Value>) -> Result<Vec<Value>> {
    let records = SourceRecords::new(&[("space_holds", holds), ("worktree_accesses", accesses)])?;
    let derived = derive(&records.sources())?;
    Ok(derived.into_iter().map(|(_, access)| access).collect())
}

fn access(space: &str, worktree: &str, access: &str) -> Value {
    json!({"space_id": space, "worktree_id": worktree, "access": access})
}

fn held(mut access: Value, reason: &str) -> Value {
    access["hold"] = json!({ "reason": reason });
    access
}

fn hold(space: &str, name: &str, placed_by: &str) -> Value {
    json!({"space_id": space, "name": name, "placed_by": placed_by, "created_at": 1})
}

#[test]
fn the_user_holds_what_a_space_they_held_writes_or_holds() -> Result<()> {
    let mut with_reason = hold("reasoned", "a", "user");
    with_reason["reason"] = json!("Keep the logs");
    let holds = vec![
        with_reason,
        hold("reasoned", "b", "user"),
        hold("named", "demo", "user"),
        hold("agents", "c", "agent"),
        hold("chat", "d", "user"),
    ];
    let accesses = vec![
        access("reasoned", "written", "write"),
        access("reasoned", "only-read", "read"),
        held(access("named", "read-and-held", "read"), "reviews it"),
        access("agents", "agents", "write"),
        access("free", "free", "write"),
    ];

    let root = SpaceId::ROOT;
    assert_eq!(
        derived(holds, accesses)?,
        [
            held(access(root, "read-and-held", "read"), "demo"),
            held(access(root, "written", "read"), "Keep the logs"),
        ]
    );
    Ok(())
}

#[test]
fn an_access_the_user_has_keeps_its_level_and_its_hold() -> Result<()> {
    let root = SpaceId::ROOT;
    let holds = vec![hold("work", "demo", "user")];
    let accesses = vec![
        access("work", "users-writes", "write"),
        access("work", "users-held", "write"),
        access(root, "users-writes", "write"),
        held(access(root, "users-held", "read"), "Mine"),
    ];

    assert_eq!(
        derived(holds, accesses)?,
        [held(access(root, "users-writes", "write"), "demo")]
    );
    Ok(())
}
