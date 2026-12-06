//! The reopens of findings a running review holds until it is submitted,
//! and those it posted, each operation in the caller's transaction.
use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::{daemon::Records, reviews::ReviewId};

shoal_store::stored_record! {
    /// A review's reopen of a finding beside the review and the thread.
    ReopenRecord(Reopen) in review_reopens.record;
    schema = crate::SCHEMA;
    samples = tests::reopens();
}

/// A reopen: held with the reason its post gives, or posted.
#[derive(Serialize, Deserialize, JsonSchema)]
struct Reopen {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

/// Hold, until running review `id` is submitted, its reopen of the finding
/// whose thread is `thread`, with the `reason` its post gives.
pub(crate) fn hold(db: &Write<'_>, id: ReviewId, thread: i64, reason: &str) -> Result<()> {
    let held = Reopen {
        reason: Some(reason.to_owned()),
    };
    db.execute(
        "INSERT INTO review_reopens(review_id,thread_id,record) VALUES (?1,?2,?3)
            ON CONFLICT(review_id,thread_id) DO UPDATE SET record=excluded.record",
        params![id, thread, Json::<ReopenRecord>::new(held)],
    )?;
    Ok(())
}

/// Post the reopens review `id` held in the threads of the workspace
/// `workspace`, dropping each whose thread is no longer a finding resolved
/// `fixed`.
pub(crate) fn post_held(
    tx: &Write<'_>,
    records: &dyn Records,
    id: ReviewId,
    (workspace, reviewer): (&SpaceId, &SpaceId),
) -> Result<()> {
    for (thread, reason) in held(tx, id)? {
        let spaces = (workspace, reviewer);
        if (records.threads()).reopen_finding(tx, spaces, thread, &reason)? {
            mark_posted(tx, id, thread)?;
        } else {
            discard(tx, id, thread)?;
        }
    }
    Ok(())
}

/// Record that review `id` posted its reopen of the thread `thread`.
fn mark_posted(tx: &Write<'_>, id: ReviewId, thread: i64) -> Result<()> {
    let posted = Json::<ReopenRecord>::new(Reopen { reason: None });
    tx.execute(
        "UPDATE review_reopens SET record=?3 WHERE review_id=?1 AND thread_id=?2",
        params![id, thread, posted],
    )?;
    Ok(())
}

/// Drop review `id`'s reopen of the thread `thread`.
fn discard(tx: &Write<'_>, id: ReviewId, thread: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM review_reopens WHERE review_id=?1 AND thread_id=?2",
        params![id, thread],
    )?;
    Ok(())
}

/// The threads whose reopens review `id` holds, each with its reason.
fn held(db: &Connection, id: ReviewId) -> Result<Vec<(i64, String)>> {
    let mut statement =
        db.prepare("SELECT thread_id,record FROM review_reopens WHERE review_id=?1")?;
    let reopens = statement.query_map([id], |row| {
        let reopen = row.get::<_, Json<ReopenRecord>>(1)?.into_inner();
        Ok((row.get(0)?, reopen.reason))
    })?;
    let reopens = reopens.collect::<rusqlite::Result<Vec<(i64, Option<String>)>>>()?;
    Ok((reopens.into_iter())
        .filter_map(|(thread, reason)| Some((thread, reason?)))
        .collect())
}

/// Drop every reopen of review `id`, held or posted.
pub(crate) fn drop_all(tx: &Write<'_>, id: ReviewId) -> Result<()> {
    tx.execute("DELETE FROM review_reopens WHERE review_id=?1", [id])?;
    Ok(())
}

/// The threads review `id` reopened or holds reopens of, in the order it
/// did.
pub(crate) fn threads(db: &Connection, id: ReviewId) -> Result<Vec<i64>> {
    Ok(db
        .prepare("SELECT thread_id FROM review_reopens WHERE review_id=?1 ORDER BY rowid")?
        .query_map([id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
