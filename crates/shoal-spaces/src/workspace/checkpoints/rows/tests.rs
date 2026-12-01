use super::*;
use crate::model::CheckpointCause;
use crate::time::UnixTime;
use shoal_protocol::test_support;
use shoal_store::test_support::seeds;
use std::path::Path;

/// Checkpoints as their rows keep them, which take every part of their
/// shape.
pub(super) fn samples() -> Vec<StoredCheckpoint> {
    let head = "a".repeat(40);
    let commit = "b".repeat(40);
    let samples = serde_json::json!([
        {"name": "before", "cause": "manual", "branch": "topic", "head": head,
            "commit": commit, "files_omitted": true, "created_at": 1},
        {"cause": "agent_stopped", "branch": null, "head": head, "commit": head,
            "files_omitted": false, "created_at": 2},
        {"cause": "restore", "branch": "topic", "head": head, "commit": commit,
            "files_omitted": false, "created_at": 3},
        {"cause": "removal", "branch": "topic", "head": head, "commit": commit,
            "files_omitted": false, "created_at": 4},
        {"cause": "start", "branch": "copy", "head": head, "commit": commit,
            "files_omitted": false, "created_at": 5},
        {"cause": "refresh", "branch": "copy", "head": head, "commit": commit,
            "files_omitted": false, "created_at": 6},
    ]);
    serde_json::from_value(samples).unwrap()
}

#[test]
fn a_checkpoint_round_trips_through_its_columns_and_json() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    seeds::repository(db, &test_support::repository("repo", Path::new("/repo")))?;
    let kept = Checkpoint {
        workspace_id: "workspace".into(),
        repository_id: "repo".into(),
        number: 3.into(),
        name: Some("before".into()),
        cause: CheckpointCause::Manual,
        branch: Some("topic".parse()?),
        head: "a".repeat(40).parse()?,
        commit: "b".repeat(40).parse()?,
        files_omitted: true,
        created_at: UnixTime::from_seconds(1),
        expires_at: UnixTime::from_seconds(2),
    };
    insert(db, &kept)?;
    let record: String = db.query_row("SELECT record FROM checkpoints", [], |row| row.get(0))?;
    assert!(!record.contains("expires_at"), "{record}");
    let read = db.query_row(
        &format!("SELECT {} FROM checkpoints c", columns("c")),
        [],
        checkpoint,
    )?;
    assert_eq!(read, kept);
    Ok(())
}
