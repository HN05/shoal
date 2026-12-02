//! The rows of `merges`: each merge's repository and method, which SQL
//! keys or checks, and the record of the rest.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};
use shoal_store::Write;
use shoal_store::records::Json;

use super::{LocalMerge, RecordedMerge};
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a local merge keeps beside its repository and method.
    MergeRecord(StoredMerge) in merges.record;
    schema = crate::SCHEMA;
    samples = tests::merges();
}

/// What a merge's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct StoredMerge {
    default_branch: BranchName,
    workspace_id: SpaceId,
    /// The workspace's name when it merged.
    workspace: String,
    branch: BranchName,
    source_commit: CommitId,
    previous_commit: CommitId,
    result_commit: CommitId,
    merged_at: UnixTime,
}

pub(super) fn insert(db: &Write<'_>, merge: &LocalMerge) -> Result<()> {
    let stored = StoredMerge {
        default_branch: merge.default_branch.clone(),
        workspace_id: merge.workspace_id.clone(),
        workspace: merge.workspace.clone(),
        branch: merge.branch.clone(),
        source_commit: merge.source.clone(),
        previous_commit: merge.previous.clone(),
        result_commit: merge.result.clone(),
        merged_at: UnixTime::now(),
    };
    db.execute(
        "INSERT INTO merges(repository_id,method,record) VALUES (?1,?2,?3)",
        params![
            merge.repository_id,
            merge.method,
            Json::<MergeRecord>::new(stored)
        ],
    )?;
    Ok(())
}

/// The merges of the repository `repository_id` into `default`, oldest
/// first.
pub(super) fn list(
    db: &Connection,
    repository_id: &RepositoryId,
    default: &BranchName,
) -> Result<Vec<RecordedMerge>> {
    let mut statement = db.prepare_cached(
        "SELECT id,repository_id,method,record FROM merges
         WHERE repository_id=?1 ORDER BY id",
    )?;
    let rows = statement.query_map([repository_id], row)?;
    let merges = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(into(merges, default))
}

/// Of `merges`, those into `default`.
fn into(merges: Vec<RecordedMerge>, default: &BranchName) -> Vec<RecordedMerge> {
    (merges.into_iter())
        .filter(|recorded| recorded.merge.default_branch == *default)
        .collect()
}

/// Every recorded merge, oldest first.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn all(db: &Connection) -> Result<Vec<RecordedMerge>> {
    let mut statement =
        db.prepare("SELECT id,repository_id,method,record FROM merges ORDER BY id")?;
    let rows = statement.query_map([], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Point `recorded` at the commits that took the place of its own in
/// `rewritten`, where any did.
pub(super) fn rewrite(
    db: &Write<'_>,
    recorded: &RecordedMerge,
    rewritten: &HashMap<CommitId, CommitId>,
) -> Result<()> {
    let commit = |commit: &CommitId| rewritten.get(commit).unwrap_or(commit).clone();
    let mut stored = stored(db, recorded.id)?;
    let (previous, result) = (
        commit(&stored.previous_commit),
        commit(&stored.result_commit),
    );
    if (&previous, &result) == (&stored.previous_commit, &stored.result_commit) {
        return Ok(());
    }
    (stored.previous_commit, stored.result_commit) = (previous, result);
    db.execute(
        "UPDATE merges SET record=?2 WHERE id=?1",
        params![recorded.id, Json::<MergeRecord>::new(stored)],
    )?;
    Ok(())
}

fn stored(db: &Connection, id: i64) -> Result<StoredMerge> {
    let record: Json<MergeRecord> =
        db.query_row("SELECT record FROM merges WHERE id=?1", [id], |row| {
            row.get(0)
        })?;
    Ok(record.into_inner())
}

pub(super) fn delete(db: &Write<'_>, ids: &[i64]) -> Result<()> {
    for id in ids {
        db.execute("DELETE FROM merges WHERE id=?1", [id])?;
    }
    Ok(())
}

fn row(row: &Row<'_>) -> rusqlite::Result<RecordedMerge> {
    let stored = row.get::<_, Json<MergeRecord>>("record")?.into_inner();
    Ok(RecordedMerge {
        id: row.get("id")?,
        merge: LocalMerge {
            repository_id: row.get("repository_id")?,
            default_branch: stored.default_branch,
            workspace_id: stored.workspace_id,
            workspace: stored.workspace,
            branch: stored.branch,
            source: stored.source_commit,
            previous: stored.previous_commit,
            result: stored.result_commit,
            method: row.get("method")?,
        },
    })
}

#[cfg(test)]
mod tests;
