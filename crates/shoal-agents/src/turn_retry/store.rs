//! How the store keeps each space's turn retry: core's record holds the
//! execution it retries and whether it was delivered, and the agents'
//! record the rest, keyed on it.
use anyhow::Result;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
#[cfg(test)]
use shoal_protocol::executions::AccountFingerprint;
use shoal_protocol::executions::UpstreamAccount;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::turn_retries::{self, StoredTurnRetry, TurnRetryKind, TurnRetryWriter};
use shoal_store::{Key, State, Write};

use super::RESET_MARGIN;
use crate::state::TurnFailure;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A space's turn retry: the failure it retries, its attempt, when it is
    /// due, the reset it waits past and the key of the upstream limit whose
    /// lift it waits for. It goes with core's record of the retry.
    pub(crate) RetryKind(StoredSpaceRetry) kind turn_retries {
        const REFERENCES: &'static [Reference<StoredSpaceRetry>] = &[RETRIED];

        fn key(stored: &StoredSpaceRetry) -> Key {
            Key::new(stored.space_id.as_str())
        }

        fn space(stored: &StoredSpaceRetry) -> Option<SpaceId> {
            Some(stored.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = RetryWriter;
    samples = (retry_samples().into_iter().zip(0..))
        .map(|(retry, at)| StoredSpaceRetry {
            space_id: format!("space-{at}").into(),
            retry,
        })
        .collect();
}

/// The agents' record of a retry goes with core's.
const RETRIED: Reference<StoredSpaceRetry> = Reference::kind::<TurnRetryKind>(
    "retried",
    |stored| Some(Key::new(stored.space_id.as_str())),
    OnRemove::Cascade,
);

/// A space's retry, as its kind keeps it.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSpaceRetry {
    space_id: SpaceId,
    #[serde(flatten)]
    retry: StoredRetry,
}

/// Retries of each failure, and of an upstream limit's key with a model
/// and without.
#[cfg(test)]
fn retry_samples() -> Vec<StoredRetry> {
    vec![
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
    ]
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

/// What `state` records of the retry core's record `retried` holds.
fn recorded_of(state: &State, retried: &StoredTurnRetry) -> Option<Recorded> {
    let stored = state.get::<RetryKind>(&Key::new(retried.space_id.as_str()))?;
    Some(Recorded {
        space: retried.space_id.clone(),
        execution: retried.execution_id.clone(),
        delivered: retried.delivered,
        retry: stored.retry.clone(),
    })
}

/// The retry of the space `id`, delivered or not.
pub fn get(state: &State, id: &SpaceId) -> Option<Recorded> {
    recorded_of(state, turn_retries::get(state, id)?)
}

/// Each retry not delivered yet, of every space or only those of the
/// execution `execution`.
pub fn pending(state: &State, execution: Option<&ExecutionId>) -> Vec<Recorded> {
    let retried: Vec<&StoredTurnRetry> = match execution {
        Some(execution) => turn_retries::of_execution(state, execution).collect(),
        None => turn_retries::all(state).collect(),
    };
    (retried.into_iter())
        .filter(|retried| !retried.delivered)
        .filter_map(|retried| recorded_of(state, retried))
        .collect()
}

/// Record `retry` of the failed turn of `execution` as the space `id`'s,
/// not delivered, in place of the one it had.
pub fn put(tx: &Write<'_>, id: &SpaceId, execution: &ExecutionId, retry: StoredRetry) {
    let retried = StoredTurnRetry {
        space_id: id.clone(),
        execution_id: execution.clone(),
        delivered: false,
    };
    tx.put(&TurnRetryWriter::new(), retried);
    set(tx, id, retry);
}

/// Keep `retry` as the space `id`'s retry, which stays as delivered as it
/// was.
pub fn set(tx: &Write<'_>, id: &SpaceId, retry: StoredRetry) {
    let space_id = id.clone();
    tx.put(&RetryWriter::new(), StoredSpaceRetry { space_id, retry });
}

/// Record the space `id`'s retry delivered.
pub fn mark_delivered(tx: &Write<'_>, id: &SpaceId) {
    if let Some(retried) = turn_retries::get(&tx.state(), id) {
        let delivered = StoredTurnRetry {
            delivered: true,
            ..retried.clone()
        };
        tx.put(&TurnRetryWriter::new(), delivered);
    }
}

/// Drop the space `id`'s retry, or only one `delivered` or not.
pub fn delete(tx: &Write<'_>, id: &SpaceId, delivered: Option<bool>) {
    let state = tx.state();
    let retried = turn_retries::get(&state, id);
    if retried
        .is_some_and(|retried| delivered.is_none_or(|delivered| retried.delivered == delivered))
    {
        tx.remove(&TurnRetryWriter::new(), &Key::new(id.as_str()));
    }
}

/// Drop the retry of the failed turn of `execution`, which ended, unless a
/// restore of it waits in the queue to deliver it.
pub fn execution_ended(tx: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    if !shoal_store::exists(
        tx,
        "SELECT 1 FROM agent_queue WHERE execution_id=?1",
        [execution],
    )? {
        forget_of_execution(tx, execution, |_| true);
    }
    Ok(())
}

/// Drop the retry of the failed turn of `execution`, whose restore left the
/// queue, while it is undelivered and the execution has ended. A delivered
/// one stays until the turn it started ends, which a restore the daemon
/// starts runs in a new execution.
pub fn restore_ended(tx: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    if !execution_recorded(tx, execution)? {
        forget_of_execution(tx, execution, |retried| !retried.delivered);
    }
    Ok(())
}

/// Whether the store still records the execution `id`.
fn execution_recorded(db: &Connection, id: &ExecutionId) -> Result<bool> {
    shoal_store::exists(db, "SELECT 1 FROM executions WHERE id=?1", [id])
}

/// Forget the retries of the failed turns of `execution` that `forgets`.
fn forget_of_execution(
    tx: &Write<'_>,
    execution: &ExecutionId,
    forgets: impl Fn(&StoredTurnRetry) -> bool,
) {
    let state = tx.state();
    for retried in turn_retries::of_execution(&state, execution).filter(|retried| forgets(retried))
    {
        tx.remove(
            &TurnRetryWriter::new(),
            &Key::new(retried.space_id.as_str()),
        );
    }
}
