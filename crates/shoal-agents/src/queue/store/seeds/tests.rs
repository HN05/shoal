use anyhow::Result;
use shoal_store::agent_queue::EntryState;
use shoal_store::test_support::{migrated_with, seeded, seeds::ready_workspace};

use super::*;

#[test]
fn seeded_queue_entries_of_each_recorded_kind_meet_the_schema() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let workspace = seeded(&mut db, |tx| ready_workspace(tx, "repo", "work", "feature"))?;
    let job = serde_json::from_value(serde_json::json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": null, "commit": "abc", "trigger": "other"},
    }))?;
    let entries = [
        QueueEntry::new("launch", QueueKind::Launch, EntryState::Queued),
        QueueEntry {
            space: Some(workspace.id.clone()),
            execution: Some("stopped".into()),
            automatic: true,
            ..QueueEntry::new("restore", QueueKind::Restore, EntryState::Queued)
        },
        QueueEntry {
            repository: Some("repo".into()),
            job: Some(job),
            ..QueueEntry::new("job", QueueKind::Job, EntryState::Starting)
        },
    ];
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    for entry in &entries {
        queue_entry(&tx, entry)?;
    }
    let state = tx.state();
    let recorded: Vec<QueueKind> = (record::entries(&state).into_iter())
        .map(|entry| entry.kind())
        .collect();
    assert_eq!(
        recorded,
        [QueueKind::Launch, QueueKind::Restore, QueueKind::Job]
    );
    Ok(())
}
