use super::*;
use shoal_protocol::test_support;
use shoal_store::test_support::{seeds, write_with};
use std::path::Path;

/// Checkpoints as their records keep them, which take every part of their
/// shape.
pub(super) fn samples() -> Vec<StoredCheckpoint> {
    let head = "a".repeat(40);
    let commit = "b".repeat(40);
    let samples = serde_json::json!([
        {"workspace_id": "work", "number": 1, "repository_id": "repo", "name": "before",
            "cause": "manual", "branch": "topic", "head": head, "commit": commit,
            "files_omitted": true, "created_at": 1, "expires_at": 100},
        {"workspace_id": "work", "number": 2, "repository_id": "repo",
            "cause": "agent_stopped", "branch": null, "head": head, "commit": head,
            "files_omitted": false, "created_at": 2, "expires_at": 101},
        {"workspace_id": "work", "number": 3, "repository_id": "repo", "cause": "restore",
            "branch": "topic", "head": head, "commit": commit, "files_omitted": false,
            "created_at": 3, "expires_at": 102},
        {"workspace_id": "work", "number": 4, "repository_id": "repo", "cause": "removal",
            "branch": "topic", "head": head, "commit": commit, "files_omitted": false,
            "created_at": 4, "expires_at": 103},
        {"workspace_id": "work", "number": 5, "repository_id": "repo", "cause": "start",
            "branch": "copy", "head": head, "commit": commit, "files_omitted": false,
            "created_at": 5, "expires_at": 104},
        {"workspace_id": "work", "number": 6, "repository_id": "repo", "cause": "refresh",
            "branch": "copy", "head": head, "commit": commit, "files_omitted": false,
            "created_at": 6, "expires_at": 105},
    ]);
    serde_json::from_value(samples).unwrap()
}

fn numbered(number: u64) -> Checkpoint {
    Checkpoint {
        workspace_id: "workspace".into(),
        repository_id: "repo".into(),
        number: CheckpointNumber::new(number),
        name: None,
        cause: CheckpointCause::Manual,
        branch: None,
        head: CommitId::from("a".repeat(40)),
        commit: CommitId::from("b".repeat(40)),
        files_omitted: false,
        created_at: UnixTime::from_seconds(1),
        expires_at: UnixTime::from_seconds(2),
    }
}

#[test]
fn a_workspace_lists_its_checkpoints_by_number() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    seeds::repository(&tx, &test_support::repository("repo", Path::new("/repo")))?;
    for number in [10, 2, 1] {
        put(&tx, &numbered(number));
    }
    let numbers: Vec<u64> = (of_workspace(&tx.state(), &"workspace".into()).into_iter())
        .map(|checkpoint| checkpoint.number.get())
        .collect();
    assert_eq!(numbers, [1, 2, 10]);
    Ok(())
}
