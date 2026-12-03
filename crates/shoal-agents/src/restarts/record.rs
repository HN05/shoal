//! The store side of the restarts the daemon took for later: one per space,
//! each an operation of the agents' operations table. Each record is a new
//! operation, whose ID tells a newer request's record from the one it
//! replaced. A restart the daemon began stays recorded until the agent's
//! restore applies its options, so a wrapper that reattaches meanwhile
//! reads it.
use anyhow::{Result, ensure};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::config::permissions::PermissionChange;
use shoal_store::Write;
use shoal_store::among::Among;
use shoal_store::operations::{self, Operation, OperationId};
use shoal_store::transitions::Transition;
use std::collections::HashSet;

use super::decide::{Event, Next, decide};
use super::steps::{RestartState, RestartSteps};
use crate::agent_operations::{AgentOperation, AgentOperationKind, AgentOperations};
use crate::follow_ups::FollowUps;
use crate::model::AgentRestart;
use shoal_daemon_base::signals::Wake;

/// What a restart's operation keeps: the agent it is for, who asked for it
/// and how the agent restarts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RestartRecord {
    execution: ExecutionId,
    /// None for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asked_by: Option<SpaceId>,
    restart: StoredRestart,
}

impl RestartRecord {
    /// The record that follows its agent to `execution`.
    pub(super) fn following(&self, execution: &ExecutionId) -> Self {
        Self {
            execution: execution.to_owned(),
            ..self.clone()
        }
    }
}

/// What a restart's record keeps of its [`AgentRestart`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct StoredRestart {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    wait: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    in_place: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sequential: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    change: Option<PermissionChange>,
}

impl From<&AgentRestart> for StoredRestart {
    fn from(restart: &AgentRestart) -> Self {
        let AgentRestart {
            wait,
            in_place,
            sequential,
            change,
        } = restart.clone();
        Self {
            wait,
            in_place,
            sequential,
            change,
        }
    }
}

impl From<StoredRestart> for AgentRestart {
    fn from(stored: StoredRestart) -> Self {
        let StoredRestart {
            wait,
            in_place,
            sequential,
            change,
        } = stored;
        Self {
            wait,
            in_place,
            sequential,
            change,
        }
    }
}

/// A restart the daemon took for later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub space_id: SpaceId,
    /// The execution the agent ran as when the restart was asked for, which
    /// one a restart runs it as later followed.
    pub execution: ExecutionId,
    pub restart: AgentRestart,
    /// The space whose process asked for it; none for the user.
    pub asked_by: Option<SpaceId>,
    /// The daemon began it, so it goes on until the agent's restore
    /// applies its options or the agent goes.
    pub begun: bool,
}

impl Recorded {
    fn record(&self) -> RestartRecord {
        RestartRecord {
            execution: self.execution.clone(),
            asked_by: self.asked_by.clone(),
            restart: StoredRestart::from(&self.restart),
        }
    }
}

/// A restart as its operation records it.
struct Restart {
    id: OperationId,
    space_id: SpaceId,
    state: RestartState,
    record: RestartRecord,
}

impl Restart {
    fn read(operation: Operation<AgentOperations>) -> Result<Self> {
        let state = operation.state()?;
        let AgentOperation::Restart(record) = operation.record;
        Ok(Self {
            id: operation.id,
            space_id: operation.subject,
            state,
            record,
        })
    }

    fn recorded(&self) -> Recorded {
        let record = self.record.clone();
        Recorded {
            space_id: self.space_id.clone(),
            execution: record.execution,
            restart: record.restart.into(),
            asked_by: record.asked_by,
            begun: self.state == RestartState::Begun,
        }
    }

    fn is_for(&self, execution: &ExecutionId) -> bool {
        self.record.execution == *execution
    }
}

/// Every recorded restart, in the order they were recorded.
fn restarts(db: &Connection) -> Result<Vec<Restart>> {
    (operations::of_kind::<AgentOperations>(db, AgentOperationKind::Restart)?.into_iter())
        .map(Restart::read)
        .collect()
}

/// The restart recorded for the space `id`, if it has one.
fn restart(db: &Connection, id: &SpaceId) -> Result<Option<Restart>> {
    let operations = operations::of_subject::<AgentOperations>(db, id)?.into_iter();
    (operations.filter(|operation| operation.kind == AgentOperationKind::Restart))
        .map(Restart::read)
        .next()
        .transpose()
}

/// The restart recorded as `generation`, while it runs.
fn of_generation(db: &Connection, generation: OperationId) -> Result<Option<Restart>> {
    let operation = operations::get::<AgentOperations>(db, generation)?;
    let restart = operation.filter(|operation| operation.kind == AgentOperationKind::Restart);
    restart.map(Restart::read).transpose()
}

/// Decides how `event` changes `restart` and records what the decision
/// changed.
fn change(tx: &Write<'_>, restart: &Restart, event: &Event<'_>) -> Result<FollowUps> {
    let decision = decide(restart.state, &restart.record, event);
    let id = restart.id;
    match decision.next {
        Next::Finish => {
            operations::finish::<AgentOperations>(tx, id)?;
            return Ok(decision.follow_ups);
        }
        Next::Stay => {}
        Next::Move(to) => {
            let moved = RestartSteps::transition(tx, &id, &[restart.state], to)?;
            ensure!(
                moved == Transition::Moved,
                "restart {id} changed while its decision was recorded"
            );
        }
    }
    if let Some(record) = decision.record {
        operations::rewrite::<AgentOperations>(tx, id, AgentOperation::Restart(record))?;
    }
    Ok(decision.follow_ups)
}

/// Decides how `event` changes each restart recorded for the agent that
/// runs as `execution`.
fn change_of_execution(
    tx: &Write<'_>,
    execution: &ExecutionId,
    event: &Event<'_>,
) -> Result<FollowUps> {
    let mut theirs = restarts(tx)?
        .into_iter()
        .filter(|restart| restart.is_for(execution));
    theirs.try_fold(FollowUps::default(), |follow_ups, restart| {
        Ok(follow_ups.and(change(tx, &restart, event)?))
    })
}

/// Keep `recorded` for later, not begun, replacing what the space had. The
/// watcher of turn ends acts on it.
pub fn keep(db: &Write<'_>, recorded: &Recorded) -> Result<FollowUps> {
    let (_, replaced) = put(db, recorded)?;
    Ok(replaced.and(FollowUps::wake(Wake::Agents)))
}

/// Record `recorded`, not begun, replacing what the space had, returning
/// the generation it takes.
pub(super) fn put(db: &Write<'_>, recorded: &Recorded) -> Result<(OperationId, FollowUps)> {
    let (_, replaced) = take(db, &recorded.space_id)?;
    let generation = operations::start::<AgentOperations>(
        db,
        &recorded.space_id,
        AgentOperationKind::Restart,
        &RestartState::Waiting,
        AgentOperation::Restart(recorded.record()),
    )?;
    Ok((generation, replaced))
}

/// Record `recorded` as begun, which `claim` carries out, replacing what the
/// space had, returning the generation it takes.
pub fn put_begun(
    db: &Write<'_>,
    recorded: &Recorded,
    claim: ClaimId,
) -> Result<(OperationId, FollowUps)> {
    let (generation, replaced) = put(db, recorded)?;
    let begun = begin(db, generation, claim)?;
    Ok((generation, replaced.and(begun)))
}

/// The restart recorded for the space `id`, which it no longer has.
pub fn take(db: &Write<'_>, id: &SpaceId) -> Result<(Option<Recorded>, FollowUps)> {
    let Some(restart) = restart(db, id)? else {
        return Ok((None, FollowUps::default()));
    };
    let follow_ups = change(db, &restart, &Event::Ended)?;
    Ok((Some(restart.recorded()), follow_ups))
}

/// The restart recorded for the space `id` that the daemon keeps for
/// later, which it no longer has; one it began goes on.
pub fn take_kept(db: &Write<'_>, id: &SpaceId) -> Result<(Option<Recorded>, FollowUps)> {
    let Some(restart) = restart(db, id)? else {
        return Ok((None, FollowUps::default()));
    };
    let follow_ups = change(db, &restart, &Event::Cancel)?;
    let kept = restart.recorded();
    Ok(((!kept.begun).then_some(kept), follow_ups))
}

/// The restart recorded for the space `id`, with its generation, if it has
/// one.
pub fn find_generation(db: &Connection, id: &SpaceId) -> Result<Option<(Recorded, OperationId)>> {
    Ok(restart(db, id)?.map(|restart| (restart.recorded(), restart.id)))
}

/// Forget the restart of `generation`, which ended, unless a newer
/// request's record replaced it already.
pub fn take_generation(db: &Write<'_>, generation: OperationId) -> Result<FollowUps> {
    match of_generation(db, generation)? {
        Some(restart) => change(db, &restart, &Event::Ended),
        None => Ok(FollowUps::default()),
    }
}

/// Mark the restart of `generation` as begun, which `claim` carries out,
/// before it stops the agent. A wrapper that reattaches to the next daemon
/// continues it.
pub fn begin(db: &Write<'_>, generation: OperationId, claim: ClaimId) -> Result<FollowUps> {
    let Some(restart) = of_generation(db, generation)? else {
        return Ok(FollowUps::default());
    };
    let follow_ups = change(db, &restart, &Event::Begin)?;
    operations::claim::<AgentOperations>(db, generation, &claim)?;
    Ok(follow_ups)
}

/// Let the restart of `generation`, which the restart under way did not
/// take, begin again.
pub fn not_begun(db: &Write<'_>, generation: OperationId) -> Result<FollowUps> {
    match of_generation(db, generation)? {
        Some(restart) => change(db, &restart, &Event::Undelivered),
        None => Ok(FollowUps::default()),
    }
}

/// The begun restart recorded for the agent that runs as `execution`, with
/// its generation, which its wrapper continues.
pub fn begun(
    db: &Connection,
    execution: &ExecutionId,
) -> Result<Option<(AgentRestart, OperationId)>> {
    let begun = (restarts(db)?.into_iter())
        .find(|restart| restart.is_for(execution) && restart.state == RestartState::Begun);
    Ok(begun.map(|restart| (restart.record.restart.into(), restart.id)))
}

/// Forget the begun restarts of `generations`, whose options a restore
/// applied.
pub fn applied(db: &Write<'_>, generations: &[OperationId]) -> Result<FollowUps> {
    generations
        .iter()
        .try_fold(FollowUps::default(), |follow_ups, &generation| {
            let applied = match of_generation(db, generation)? {
                Some(restart) => change(db, &restart, &Event::Applied)?,
                None => FollowUps::default(),
            };
            Ok(follow_ups.and(applied))
        })
}

/// Let the restart begun for the agent that runs as `execution` begin
/// again, as its wrapper still runs the agent it never stopped.
pub fn undelivered(db: &Write<'_>, execution: &ExecutionId) -> Result<FollowUps> {
    change_of_execution(db, execution, &Event::Undelivered)
}

/// Follow the agent that ran as `from` to `to`, the execution a new
/// wrapper runs it as after a restart, whose registration applied the
/// options of the restarts of `applied`.
pub fn follow(
    db: &Write<'_>,
    from: &ExecutionId,
    to: &ExecutionId,
    applied: &[OperationId],
) -> Result<FollowUps> {
    let forgotten = self::applied(db, applied)?;
    Ok(forgotten.and(change_of_execution(db, from, &Event::Followed(to))?))
}

/// How the agent of the space `id` restarts once the daemon acts on the
/// restart it keeps for later, if it does; one it began is under way.
pub fn current(db: &Connection, id: &SpaceId) -> Result<Option<AgentRestart>> {
    let kept = find(db, id)?.filter(|recorded| !recorded.begun);
    Ok(kept.map(|recorded| recorded.restart))
}

/// Every recorded restart, in the order they were recorded.
pub fn all(db: &Connection) -> Result<Vec<Recorded>> {
    Ok(restarts(db)?.iter().map(Restart::recorded).collect())
}

/// The restart recorded for the space `id`, if it has one.
pub fn find(db: &Connection, id: &SpaceId) -> Result<Option<Recorded>> {
    Ok(restart(db, id)?.map(|restart| restart.recorded()))
}

/// The spaces `among` covers whose agent a restart the daemon began
/// replaces.
pub fn restarting_among(db: &Connection, among: &Among) -> Result<HashSet<SpaceId>> {
    let begun = (restarts(db)?.into_iter())
        .filter(|restart| restart.state == RestartState::Begun)
        .filter(|restart| among.ids().contains(&restart.space_id));
    Ok(begun.map(|restart| restart.space_id).collect())
}

#[cfg(test)]
pub(crate) mod tests;
