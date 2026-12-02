//! Telling of a failed turn Shoal does not retry: once per execution until
//! its agent ends a turn normally, so a run of failed turns adds one
//! notification rather than one each.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

use super::cancel;
use crate::{
    Agents,
    daemon::Daemon,
    model::Space,
    state::{AgentState, TurnFailure},
};

shoal_store::stored_record! {
    /// The failure that ended an execution's turn Shoal did not retry.
    pub UnretriedRecord(StoredUnretried) in execution_unretried_turns.record;
    schema = crate::SCHEMA;
    samples = [
        TurnFailure::RateLimited,
        TurnFailure::Overloaded,
        TurnFailure::ServerError,
        TurnFailure::Other,
    ]
    .map(|failure| StoredUnretried { failure })
    .into();
}

/// What the row of an unretried turn keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredUnretried {
    failure: TurnFailure,
}

/// Why Shoal does not retry a failed turn.
pub(crate) enum Unretried {
    /// A retry does not fix the failure.
    Unfixable,
    /// The agent's tool has `retry` off.
    RetryOff,
}

impl Unretried {
    /// Why Shoal does not retry the turn `failure` ended for an agent whose
    /// tool `retries` or not, or `None` when it does.
    pub(crate) fn of(failure: TurnFailure, retries: bool) -> Option<Self> {
        if !failure.retryable() {
            Some(Self::Unfixable)
        } else if !retries {
            Some(Self::RetryOff)
        } else {
            None
        }
    }

    fn message(&self, agent: &crate::agent::Agent, failure: TurnFailure) -> String {
        match self {
            Self::Unfixable => format!(
                "{agent}'s turn ended with an API error that a retry does not fix; check the agent"
            ),
            Self::RetryOff => format!(
                "{agent}'s turn ended with an API error ({}) and was not retried because \
                 `retry` is off; set `retry = true` under `[agents.{agent}]` to retry failed turns",
                failure.describe()
            ),
        }
    }
}

/// Drop the space's retry and note that `execution`'s turn `failure` ended
/// went unretried, together, keeping the latest failure of a run of them.
/// Whether the note is new.
fn record(
    tx: &Write<'_>,
    space_id: &SpaceId,
    execution: &ExecutionId,
    failure: TurnFailure,
) -> Result<bool> {
    cancel(tx, space_id)?;
    let noted = self::failure(tx, execution)?.is_some();
    tx.execute(
        "INSERT INTO execution_unretried_turns(execution_id,record) VALUES (?1,?2)
         ON CONFLICT(execution_id) DO UPDATE SET record=excluded.record",
        rusqlite::params![
            execution,
            Json::<UnretriedRecord>::new(StoredUnretried { failure })
        ],
    )?;
    Ok(!noted)
}

/// The failure that ended the unretried turn of `execution`, until its agent
/// ends a turn normally.
pub fn failure(db: &Connection, execution: &ExecutionId) -> Result<Option<TurnFailure>> {
    let record = db
        .query_row(
            "SELECT record FROM execution_unretried_turns WHERE execution_id=?1",
            [execution],
            |row| row.get::<_, Json<UnretriedRecord>>(0),
        )
        .optional()?;
    Ok(record.map(|record| record.into_inner().failure))
}

/// Follow a report of `state` after `previous` from `execution`, for a turn
/// no failure ended: the agent going idle from a turn ended one that went
/// through, so the next failed turn is told again.
pub fn follow_state(
    db: &Write<'_>,
    execution: Option<&ExecutionId>,
    previous: Option<AgentState>,
    state: AgentState,
) -> Result<()> {
    let went_through =
        state == AgentState::Idle && previous.is_some_and(|previous| previous != state);
    if let (true, Some(execution)) = (went_through, execution) {
        db.execute(
            "DELETE FROM execution_unretried_turns WHERE execution_id=?1",
            [execution],
        )?;
    }
    Ok(())
}

impl Agents {
    /// Drop the space's retry and tell whoever receives `agent`'s events
    /// that Shoal does not retry the turn `failure` ended in `execution`,
    /// unless it told of a failed turn of the execution since the agent last
    /// ended one normally.
    pub(crate) async fn leave_failed_turn(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        execution: &ExecutionId,
        agent: &crate::agent::Agent,
        failure: TurnFailure,
        reason: Unretried,
    ) -> Result<()> {
        let (id, execution) = (space.id.clone(), execution.to_owned());
        if self
            .store
            .write(move |tx| record(tx, &id, &execution, failure))
            .await?
        {
            let message = reason.message(agent, failure);
            let kind = shoal_daemon_base::alerts::AlertKind::TurnFailed;
            (daemon
                .alerts()
                .notify_space(&space.name, &space.id, kind, message))
            .await;
        }
        Ok(())
    }
}
