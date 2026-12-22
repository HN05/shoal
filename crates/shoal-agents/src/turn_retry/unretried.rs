//! Telling of a failed turn Shoal does not retry: once per execution until
//! its agent ends a turn normally, so a run of failed turns adds one
//! notification rather than one each.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};

use super::cancel;
use crate::alerting::Alerting;
use crate::follow_ups::FollowUps;
use crate::kind_references::{self, OfExecution};
use crate::{
    Agents,
    daemon::Daemon,
    model::Space,
    state::{AgentState, TurnFailure},
};

shoal_store::stored_record! {
    /// The failure that ended an execution's turn Shoal did not retry.
    pub(crate) UnretriedKind(StoredUnretried) kind execution_unretried_turns {
        const REFERENCES: &'static [Reference<StoredUnretried>] = &[kind_references::execution()];

        fn key(unretried: &StoredUnretried) -> Key {
            Key::new(unretried.execution_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = UnretriedWriter;
    samples = [
        TurnFailure::RateLimited,
        TurnFailure::Overloaded,
        TurnFailure::ServerError,
        TurnFailure::Other,
    ]
    .into_iter()
    .enumerate()
    .map(|(at, failure)| StoredUnretried { execution_id: format!("agent-{at}").into(), failure })
    .collect();
}

/// An unretried turn's record.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredUnretried {
    execution_id: ExecutionId,
    failure: TurnFailure,
}

impl OfExecution for StoredUnretried {
    fn execution_id(&self) -> &ExecutionId {
        &self.execution_id
    }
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
                "{agent} ended the turn after an API error. Shoal will not retry automatically. Check the agent for details"
            ),
            Self::RetryOff => format!(
                "{agent}'s turn ended with an API error ({}) and was not retried because \
                 `retry` is off; set `retry = true` under `[agents.profiles.{agent}]` to retry failed turns",
                failure.describe()
            ),
        }
    }
}

/// Drop the space's retry and note that `execution`'s turn `failure` ended
/// went unretried, together, keeping the latest failure of a run of them.
/// `alerting` records the first of a run's notice, `message`.
fn record(
    tx: &Write<'_>,
    alerting: &Alerting,
    (name, space_id): (&shoal_protocol::space_names::SpaceName, &SpaceId),
    execution: &ExecutionId,
    failure: TurnFailure,
    message: String,
) -> Result<FollowUps> {
    cancel(tx, space_id);
    let noted = self::failure(&tx.state(), execution).is_some();
    let execution_id = execution.clone();
    tx.put(
        &UnretriedWriter::new(),
        StoredUnretried {
            execution_id,
            failure,
        },
    );
    if noted {
        return Ok(FollowUps::default());
    }
    let kind = shoal_daemon_base::alerts::AlertKind::TurnFailed;
    alerting.notify_space(tx, (name, space_id), kind, message)
}

/// The failure that ended the unretried turn of `execution`, until its agent
/// ends a turn normally.
pub fn failure(state: &State, execution: &ExecutionId) -> Option<TurnFailure> {
    let unretried = state.get::<UnretriedKind>(&Key::new(execution.as_str()))?;
    Some(unretried.failure)
}

/// Follow a report of `state` after `previous` from `execution`, for a turn
/// no failure ended: the agent going idle from a turn ended one that went
/// through, so the next failed turn is told again.
pub fn follow_state(
    tx: &Write<'_>,
    execution: Option<&ExecutionId>,
    previous: Option<AgentState>,
    state: AgentState,
) {
    let went_through =
        state == AgentState::Idle && previous.is_some_and(|previous| previous != state);
    if let (true, Some(execution)) = (went_through, execution) {
        tx.remove(&UnretriedWriter::new(), &Key::new(execution.as_str()));
    }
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
        let name = space.name.clone();
        let message = reason.message(agent, failure);
        let alerting = self.alerting().await;
        let follow_ups = self
            .store
            .write(move |tx| record(tx, &alerting, (&name, &id), &execution, failure, message))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
