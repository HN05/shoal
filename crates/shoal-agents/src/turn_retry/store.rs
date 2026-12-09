//! How the store keeps each space's turn retry: core's row holds the space,
//! the execution it retries and whether it was delivered, and the agents
//! schema keeps the rest in a record keyed on that row.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
#[cfg(test)]
use shoal_protocol::executions::AccountFingerprint;
use shoal_protocol::executions::UpstreamAccount;
use shoal_store::Write;
use shoal_store::records::Json;

use super::RESET_MARGIN;
use crate::state::TurnFailure;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A space's turn retry: the failure it retries, its attempt, when it is
    /// due, the reset it waits past and the key of the upstream limit whose
    /// lift it waits for.
    pub RetryRecord(StoredRetry) in turn_retries.record;
    schema = crate::SCHEMA;
    samples = vec![
        StoredRetry {
            failure: TurnFailure::RateLimited,
            attempt: 2,
            due_at: UnixTime::from_seconds(1_795_721_037),
            resets_at: Some(UnixTime::from_seconds(1_795_720_977)),
            limit: None,
        },
        StoredRetry {
            failure: TurnFailure::Overloaded,
            attempt: 1,
            due_at: UnixTime::from_seconds(1_795_721_037),
            resets_at: None,
            limit: None,
        },
        StoredRetry {
            failure: TurnFailure::ServerError,
            attempt: 1,
            due_at: UnixTime::from_seconds(1_795_721_037),
            resets_at: None,
            limit: None,
        },
        StoredRetry {
            failure: TurnFailure::Other,
            attempt: 1,
            due_at: UnixTime::from_seconds(1_795_721_037),
            resets_at: None,
            limit: None,
        },
        StoredRetry {
            failure: TurnFailure::RateLimited,
            attempt: 1,
            due_at: UnixTime::from_seconds(1_795_721_037),
            resets_at: Some(UnixTime::from_seconds(1_795_720_977)),
            limit: Some(WaitedKey {
                account: UpstreamAccount {
                    upstream: "https://gateway.example".into(),
                    account: AccountFingerprint::of_digest("5e8b".into()),
                },
                model: Some("opus".into()),
            }),
        },
        StoredRetry {
            failure: TurnFailure::RateLimited,
            attempt: 1,
            due_at: UnixTime::from_seconds(1_795_721_037),
            resets_at: None,
            limit: Some(WaitedKey {
                account: UpstreamAccount {
                    upstream: "https://gateway.example".into(),
                    account: AccountFingerprint::of_digest("5e8b".into()),
                },
                model: None,
            }),
        },
    ];
}

/// What a space's retry keeps in its record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredRetry {
    pub failure: TurnFailure,
    pub attempt: u32,
    pub due_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<UnixTime>,
    /// The key, of a proxy with its own upstream and key, whose limit ended
    /// the turn: the retry is due once it lifts, instead of after a backoff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<WaitedKey>,
}

/// The key of an upstream limit a retry waits for: where a proxy with its
/// own key sent the refused request, and the model the request named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitedKey {
    pub account: UpstreamAccount,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl StoredRetry {
    /// It held past the upstream's `reset`, keeping a later due time and
    /// reset.
    pub fn held_past(self, reset: UnixTime) -> Self {
        Self {
            due_at: self.due_at.max(reset + RESET_MARGIN),
            resets_at: Some(self.resets_at.map_or(reset, |known| known.max(reset))),
            ..self
        }
    }
}

/// A space's recorded retry.
pub struct Recorded {
    pub space: SpaceId,
    /// The execution whose failed turn it retries.
    pub execution: ExecutionId,
    pub delivered: bool,
    pub retry: StoredRetry,
}

const SELECT: &str = "SELECT r.space_id,r.execution_id,r.delivered,t.record
    FROM space_turn_retries r JOIN turn_retries t ON t.space_id=r.space_id";

fn recorded(row: &Row<'_>) -> rusqlite::Result<Recorded> {
    Ok(Recorded {
        space: row.get(0)?,
        execution: row.get(1)?,
        delivered: row.get(2)?,
        retry: row.get::<_, Json<RetryRecord>>(3)?.into_inner(),
    })
}

/// The retry of the space `id`, delivered or not.
pub fn get(db: &Connection, id: &SpaceId) -> Result<Option<Recorded>> {
    Ok(db
        .prepare_cached(&format!("{SELECT} WHERE r.space_id=?1"))?
        .query_row([id], recorded)
        .optional()?)
}

/// Each retry not delivered yet, of every space or only those of the
/// execution `execution`.
pub fn pending(db: &Connection, execution: Option<&ExecutionId>) -> Result<Vec<Recorded>> {
    let mut statement = db.prepare_cached(&format!(
        "{SELECT} WHERE r.delivered=0 AND (?1 IS NULL OR r.execution_id=?1)"
    ))?;
    let rows = statement.query_map([execution], recorded)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Record `retry` of the failed turn of `execution` as the space `id`'s,
/// not delivered, in place of the one it had.
pub fn put(
    db: &Write<'_>,
    id: &SpaceId,
    execution: &ExecutionId,
    retry: StoredRetry,
) -> Result<()> {
    db.execute(
        "INSERT INTO space_turn_retries(space_id,execution_id,delivered) VALUES (?1,?2,0)
         ON CONFLICT(space_id) DO UPDATE SET execution_id=excluded.execution_id,delivered=0",
        params![id, execution],
    )?;
    db.execute(
        "INSERT INTO turn_retries(space_id,record) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET record=excluded.record",
        params![id, Json::<RetryRecord>::new(retry)],
    )?;
    Ok(())
}

/// Keep `retry` as the space `id`'s retry, which stays as delivered as it
/// was.
pub fn set(db: &Write<'_>, id: &SpaceId, retry: StoredRetry) -> Result<()> {
    db.execute(
        "UPDATE turn_retries SET record=?2 WHERE space_id=?1",
        params![id, Json::<RetryRecord>::new(retry)],
    )?;
    Ok(())
}

/// Record the space `id`'s retry delivered.
pub fn mark_delivered(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    db.execute(
        "UPDATE space_turn_retries SET delivered=1 WHERE space_id=?1",
        [id],
    )?;
    Ok(())
}

/// Drop the space `id`'s retry, or only one `delivered` or not.
pub fn delete(db: &Write<'_>, id: &SpaceId, delivered: Option<bool>) -> Result<()> {
    db.execute(
        "DELETE FROM space_turn_retries WHERE space_id=?1 AND (?2 IS NULL OR delivered=?2)",
        params![id, delivered],
    )?;
    Ok(())
}

/// Drop the retry of the failed turn of `execution`, which ended, unless a
/// restore of it waits in the queue to deliver it.
pub fn execution_ended(db: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    db.execute(
        "DELETE FROM space_turn_retries WHERE execution_id=?1
            AND NOT EXISTS (SELECT 1 FROM agent_queue WHERE execution_id=?1)",
        [execution],
    )?;
    Ok(())
}

/// Drop the retry of the failed turn of `execution`, whose restore left the
/// queue, while it is undelivered and the execution has ended. A delivered
/// one stays until the turn it started ends, which a restore the daemon
/// starts runs in a new execution.
pub fn restore_ended(db: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    db.execute(
        "DELETE FROM space_turn_retries WHERE execution_id=?1 AND delivered=0
            AND NOT EXISTS (SELECT 1 FROM executions WHERE id=?1)",
        [execution],
    )?;
    Ok(())
}
