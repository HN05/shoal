//! The rows of `kept_branches`: each repository's branch, and the record of
//! the commit removal kept it at.
use anyhow::Result;
use rusqlite::{Connection, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_refs::{BranchName, CommitId};
use shoal_store::Write;
use shoal_store::records::Json;

use super::Record;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a kept branch keeps beside its repository and name.
    KeptRecord(Kept) in kept_branches.record;
    schema = crate::SCHEMA;
    samples = tests::kept();
}

/// What a kept branch's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct Kept {
    head: CommitId,
    kept_at: UnixTime,
}

/// Record `record`, replacing an earlier record of the same branch.
pub(super) fn save(db: &Write<'_>, record: &Record) -> Result<()> {
    let kept = Json::<KeptRecord>::new(Kept {
        head: record.head.clone(),
        kept_at: record.kept_at,
    });
    db.execute(
        "INSERT INTO kept_branches(repository_id,branch,record) VALUES (?1,?2,?3)
            ON CONFLICT(repository_id,branch) DO UPDATE SET record=excluded.record",
        params![record.repository_id, record.branch, kept],
    )?;
    Ok(())
}

/// The kept branches of the repository `repository_id`, oldest first.
pub(super) fn list(db: &Connection, repository_id: &RepositoryId) -> Result<Vec<Record>> {
    let mut statement = db.prepare_cached(
        "SELECT repository_id,branch,record FROM kept_branches WHERE repository_id=?1",
    )?;
    let records = statement
        .query_map([repository_id], row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(oldest_first(records))
}

/// `records` by when removal kept them, then by branch.
fn oldest_first(mut records: Vec<Record>) -> Vec<Record> {
    records.sort_by(|a, b| (a.kept_at, &a.branch).cmp(&(b.kept_at, &b.branch)));
    records
}

/// Forget the kept branch `branch` of the repository `repository_id`.
pub(super) fn forget(
    db: &Write<'_>,
    repository_id: &RepositoryId,
    branch: &BranchName,
) -> Result<()> {
    db.execute(
        "DELETE FROM kept_branches WHERE repository_id=?1 AND branch=?2",
        params![repository_id, branch],
    )?;
    Ok(())
}

/// The repositories with a kept branch, in a stable order.
pub(super) fn repositories(db: &Connection) -> Result<Vec<RepositoryId>> {
    let mut statement =
        db.prepare("SELECT DISTINCT repository_id FROM kept_branches ORDER BY repository_id")?;
    let ids = statement.query_map([], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

fn row(row: &Row<'_>) -> rusqlite::Result<Record> {
    let Kept { head, kept_at } = row.get::<_, Json<KeptRecord>>("record")?.into_inner();
    Ok(Record {
        repository_id: row.get("repository_id")?,
        branch: row.get("branch")?,
        head,
        kept_at,
    })
}

#[cfg(test)]
mod tests;
