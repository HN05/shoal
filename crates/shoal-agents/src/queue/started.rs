//! The workspace each launch that left the queue started its agent in, kept
//! for a while for a client waiting to attach to it.
use std::time::Duration;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::time::UnixTime;

/// How long the workspace a launch started its agent in stays recorded
/// after the launch left the queue.
const KEPT: Duration = Duration::from_secs(15 * 60);

shoal_store::stored_record! {
    /// Where and when a launch started its agent.
    pub StartedRecord(StoredStart) in started_launches.record;
    schema = crate::SCHEMA;
    samples = vec![StoredStart {
        workspace: "work".into(),
        started_at: UnixTime::from_seconds(1_795_721_037),
    }];
}

/// What a started launch's row keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredStart {
    workspace: SpaceId,
    started_at: UnixTime,
}

impl StoredStart {
    /// Whether it is still kept at `now`.
    fn kept(&self, now: UnixTime) -> bool {
        self.started_at > now - KEPT
    }
}

/// Record that the launch `entry` started its agent in `workspace` at
/// `now`, in the transaction that takes it out of the queue, forgetting
/// launches that started long ago.
pub(super) fn record(
    tx: &Write<'_>,
    entry: &QueueEntryId,
    workspace: &SpaceId,
    now: UnixTime,
) -> Result<()> {
    let expired: Vec<QueueEntryId> = (all(tx)?.into_iter())
        .filter(|(_, start)| !start.kept(now))
        .map(|(entry, _)| entry)
        .collect();
    for expired in expired {
        tx.execute("DELETE FROM started_launches WHERE entry_id=?1", [expired])?;
    }
    let start = StoredStart {
        workspace: workspace.clone(),
        started_at: now,
    };
    tx.execute(
        "INSERT OR REPLACE INTO started_launches(entry_id,record) VALUES (?1,?2)",
        params![entry, Json::<StartedRecord>::new(start)],
    )?;
    Ok(())
}

/// The workspace the launch `entry` started its agent in, while it is kept
/// at `now`.
pub(super) fn workspace(
    db: &Connection,
    entry: &QueueEntryId,
    now: UnixTime,
) -> Result<Option<SpaceId>> {
    let record = db
        .query_row(
            "SELECT record FROM started_launches WHERE entry_id=?1",
            [entry],
            |row| row.get::<_, Json<StartedRecord>>(0),
        )
        .optional()?;
    let start = record.map(Json::into_inner);
    Ok(start
        .filter(|start| start.kept(now))
        .map(|start| start.workspace))
}

/// Every started launch, by its entry.
fn all(db: &Connection) -> Result<Vec<(QueueEntryId, StoredStart)>> {
    let mut statement = db.prepare("SELECT entry_id,record FROM started_launches")?;
    let rows = statement.query_map([], |row| {
        let record: Json<StartedRecord> = row.get(1)?;
        Ok((row.get(0)?, record.into_inner()))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
