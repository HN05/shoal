use anyhow::Result;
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

const RETRIED: Reference<StoredSpaceRetry> = Reference::kind::<TurnRetryKind>(
    "retried",
    |stored| Some(Key::new(stored.space_id.as_str())),
    OnRemove::Cascade,
);

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSpaceRetry {
    space_id: SpaceId,
    #[serde(flatten)]
    retry: StoredRetry,
}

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredRetry {
    pub failure: TurnFailure,
    pub attempt: u32,
    pub due_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<WaitedKey>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitedKey {
    pub account: UpstreamAccount,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl StoredRetry {
    pub fn held_past(self, reset: UnixTime) -> Self {
        Self {
            due_at: self.due_at.max(reset + RESET_MARGIN),
            resets_at: Some(self.resets_at.map_or(reset, |known| known.max(reset))),
            ..self
        }
    }
}

pub struct Recorded {
    pub space: SpaceId,
    pub execution: ExecutionId,
    pub delivered: bool,
    pub retry: StoredRetry,
}

fn recorded_of(state: &State, retried: &StoredTurnRetry) -> Option<Recorded> {
    let stored = state.get::<RetryKind>(&Key::new(retried.space_id.as_str()))?;
    Some(Recorded {
        space: retried.space_id.clone(),
        execution: retried.execution_id.clone(),
        delivered: retried.delivered,
        retry: stored.retry.clone(),
    })
}

pub fn get(state: &State, id: &SpaceId) -> Option<Recorded> {
    recorded_of(state, turn_retries::get(state, id)?)
}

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

pub fn put(tx: &Write<'_>, id: &SpaceId, execution: &ExecutionId, retry: StoredRetry) {
    let retried = StoredTurnRetry {
        space_id: id.clone(),
        execution_id: execution.clone(),
        delivered: false,
    };
    tx.put(&TurnRetryWriter::new(), retried);
    set(tx, id, retry);
}

pub fn set(tx: &Write<'_>, id: &SpaceId, retry: StoredRetry) {
    let space_id = id.clone();
    tx.put(&RetryWriter::new(), StoredSpaceRetry { space_id, retry });
}

pub fn mark_delivered(tx: &Write<'_>, id: &SpaceId) {
    if let Some(retried) = turn_retries::get(&tx.state(), id) {
        let delivered = StoredTurnRetry {
            delivered: true,
            ..retried.clone()
        };
        tx.put(&TurnRetryWriter::new(), delivered);
    }
}

pub fn delete(tx: &Write<'_>, id: &SpaceId, delivered: Option<bool>) {
    let state = tx.state();
    let retried = turn_retries::get(&state, id);
    if retried
        .is_some_and(|retried| delivered.is_none_or(|delivered| retried.delivered == delivered))
    {
        tx.remove(&TurnRetryWriter::new(), &Key::new(id.as_str()));
    }
}

/// A restore of it that waits in the queue delivers the retry.
pub fn execution_ended(tx: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    if shoal_store::agent_queue::of_execution(&tx.state(), execution).is_none() {
        forget_of_execution(tx, execution, |_| true);
    }
    Ok(())
}

/// A delivered retry stays until the turn it started ends, which a restore the
/// daemon starts runs in a new execution.
pub fn restore_ended(tx: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    if !execution_recorded(&tx.state(), execution) {
        forget_of_execution(tx, execution, |retried| !retried.delivered);
    }
    Ok(())
}

fn execution_recorded(state: &State, id: &ExecutionId) -> bool {
    shoal_store::executions::get(state, id).is_some()
}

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
