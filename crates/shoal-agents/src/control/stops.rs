//! The protection stops Shoal decides for agents, which the store keeps by
//! the execution that runs each, beside the turn state the agent reports;
//! the tracked agent only carries a stop to its wrapper.
use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::target_checks::idle_turn;
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};
use std::collections::HashMap;

use super::{Protection, ProtectionExt};
use crate::Agents;
use crate::execution::recovery::{Record, RecordExt as _, Stage};
use crate::executions::stop_requests;
use crate::kind_references::{self, OfExecution};
use crate::log;
use crate::saved_agents::rows;
use crate::state::AgentState;
use crate::time::UnixTime;
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    /// Why protection stopped an execution's agent, which its restore
    /// follows.
    pub(crate) StopKind(StoredStop) kind agent_stops {
        const REFERENCES: &'static [Reference<StoredStop>] = &[kind_references::execution()];

        fn key(stop: &StoredStop) -> Key {
            Key::new(stop.execution_id.as_str())
        }

        fn affects(state: &State, stop: &StoredStop) -> Vec<Affected> {
            let execution = shoal_store::executions::get(state, &stop.execution_id);
            execution.map(|execution| Affected::Space(execution.space_id.clone())).into_iter().collect()
        }
    }
    schema = crate::SCHEMA;
    writer = StopWriter;
    samples = tests::samples();
}

/// A stop's record: its execution and its [`Protection`].
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredStop {
    execution_id: ExecutionId,
    cause: EndCause,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    between_turns: bool,
    /// Whether a pause of the agent recorded the stop's alert, which a
    /// pause its reattached wrapper reports again does not repeat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    alerted: bool,
}

impl OfExecution for StoredStop {
    fn execution_id(&self) -> &ExecutionId {
        &self.execution_id
    }
}

impl StoredStop {
    fn of(execution_id: &ExecutionId, protection: &Protection) -> Self {
        let Protection {
            cause,
            between_turns,
        } = protection.clone();
        Self {
            execution_id: execution_id.clone(),
            cause,
            between_turns,
            alerted: false,
        }
    }

    fn protection(&self) -> Protection {
        Protection {
            cause: self.cause.clone(),
            between_turns: self.between_turns,
        }
    }
}

/// The stop recorded for execution `id`.
pub fn get(state: &State, id: &ExecutionId) -> Option<Protection> {
    state
        .get::<StopKind>(&Key::new(id.as_str()))
        .map(StoredStop::protection)
}

/// Every recorded stop, by execution.
pub fn all(state: &State) -> HashMap<ExecutionId, Protection> {
    (state.all::<StopKind>())
        .map(|stop| (stop.execution_id.clone(), stop.protection()))
        .collect()
}

/// The store could not record a stop, as on a full disk.
#[derive(Debug)]
pub struct Unrecorded;

impl std::fmt::Display for Unrecorded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the stop could not be recorded")
    }
}

/// What a stop saves for the agent's restore before it is delivered: the
/// cause and turn its recovery record keeps, whether load or free disk
/// space stops it, and whether the stop goes only with it saved.
pub struct Handoff<'a> {
    pub cause: &'a EndCause,
    pub turn: Option<AgentState>,
    pub for_load: bool,
    pub required: bool,
}

/// How sending a stop to an agent's wrapper went.
enum Sent {
    Delivered,
    /// Another stop of the agent, named here, came first and keeps the
    /// handoff.
    Overtaken(crate::agent::Agent),
    Disconnected,
}

/// What still holds when a stop chosen between turns is recorded: the agent
/// is idle in the turn generation it was chosen in with no subagent
/// running, and for a stop the user keeps the agent from, they have not
/// interacted with it since.
#[derive(Debug, Clone, Copy)]
pub struct Between {
    pub turn: i64,
    /// For a stop the user keeps the agent from, when they had last
    /// interacted with it as the stop was chosen.
    pub interacted: Option<Interacted>,
}

/// When the user last interacted with an agent, as a stop read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interacted(pub Option<UnixTime>);

/// Whether the agent of execution `id` is still `between` turns: a turn
/// that started since, a subagent that started, or the user's interaction
/// with it where that keeps it, keeps it.
fn still_between(state: &State, id: &ExecutionId, between: Between) -> bool {
    idle_in_turn(state, id, between)
        && !crate::subagents::runs_one(state, id, UnixTime::now())
        && match between.interacted {
            Some(interacted) => interacted_with(state, id) == interacted,
            None => true,
        }
}

/// When the user last interacted with the agent of execution `id`.
fn interacted_with(state: &State, id: &ExecutionId) -> Interacted {
    let execution = shoal_store::executions::get(state, id);
    let interacted = execution
        .and_then(|execution| crate::engagement::get(state, &execution.space_id).interacted_at);
    Interacted(interacted)
}

/// Whether the agent of execution `id` is still idle in the turn
/// generation `between` names.
fn idle_in_turn(state: &State, id: &ExecutionId, between: Between) -> bool {
    let Some((space, recorded)) = crate::turn_state::store::reported_by(state, id) else {
        return false;
    };
    idle_turn(Some(recorded.state)) && crate::turn_state::store::turn(state, &space) == between.turn
}

/// Record that `protection` stops the agent of execution `id` at its
/// space's current turn generation, unless a stop of it is recorded
/// already, or one chosen `between` turns finds that no longer holds.
/// Whether it was recorded. A disk stop reaches the wrapper before
/// protection records it, so the disk stop its pause recorded with its
/// alert, under an earlier free-space reading, counts as this one.
pub fn insert(
    db: &Write<'_>,
    id: &ExecutionId,
    protection: &Protection,
    between: Option<Between>,
) -> Result<bool> {
    if let Some(between) = between
        && !still_between(&db.state(), id, between)
    {
        return Ok(false);
    }
    if let Some(stop) = db.state().get::<StopKind>(&Key::new(id.as_str())) {
        let paused_first = stop.alerted
            && matches!(stop.cause, EndCause::DiskSpace { .. })
            && matches!(protection.cause, EndCause::DiskSpace { .. });
        if paused_first {
            set(db, id, protection);
        }
        return Ok(paused_first);
    }
    db.put(&StopWriter::new(), StoredStop::of(id, protection));
    Ok(true)
}

/// Record that `protection` stopped the agent of execution `id`, as its
/// reattaching wrapper reports it, in place of the stop recorded before,
/// whose alert stays recorded.
fn set(tx: &Write<'_>, id: &ExecutionId, protection: &Protection) {
    let alerted = alerted(&tx.state(), id);
    let stop = StoredStop {
        alerted,
        ..StoredStop::of(id, protection)
    };
    tx.put(&StopWriter::new(), stop);
}

/// Whether the alert of the stop recorded for execution `id` is recorded.
fn alerted(state: &State, id: &ExecutionId) -> bool {
    (state.get::<StopKind>(&Key::new(id.as_str()))).is_some_and(|stop| stop.alerted)
}

/// Record that the pause of the agent of execution `id` recorded the alert
/// of its stop for `protection`, recording the stop where protection has
/// yet to, as for a disk stop that reaches the wrapper first. Whether no
/// pause recorded it before.
pub(crate) fn record_alert(tx: &Write<'_>, id: &ExecutionId, protection: &Protection) -> bool {
    if alerted(&tx.state(), id) {
        return false;
    }
    let protection = get(&tx.state(), id).unwrap_or_else(|| protection.clone());
    let stop = StoredStop {
        alerted: true,
        ..StoredStop::of(id, &protection)
    };
    tx.put(&StopWriter::new(), stop);
    true
}

/// Forget the stop recorded for execution `id`.
pub fn delete(tx: &Write<'_>, id: &ExecutionId) {
    tx.remove(&StopWriter::new(), &Key::new(id.as_str()));
}

/// Forget the stop of the agent of execution `id` as it runs again, with
/// the turn state it reported before, so nothing counts it idle in a turn
/// it ended before its stop until it reports its own; its space's turn
/// count continues.
fn resume(db: &Write<'_>, id: &ExecutionId) {
    delete(db, id);
    crate::turn_state::store::forget_reported_by(db, id);
}

/// Whether a stop is recorded for execution `id`, which a report from it
/// that starts a turn defers to.
pub fn recorded(state: &State, id: &ExecutionId) -> bool {
    state.get::<StopKind>(&Key::new(id.as_str())).is_some()
}

/// The protection stop whose restore a tracked agent awaits, of the one
/// `recorded` for it: a stop request, as from `shoal stop` or a daemon
/// shutdown, cancels it when `stopped`. A restart in progress owns the
/// agent's stop when `restarting`, since a stop delivered before it refuses
/// the restart, so a record beside it is one that lost and goes.
pub fn awaited(
    recorded: Option<Protection>,
    stopped: bool,
    restarting: bool,
) -> Option<Protection> {
    recorded.filter(|_| !stopped && !restarting)
}

impl Agents {
    /// The protection stop whose restore the tracked agent of `id` awaits,
    /// as [`awaited`] says. One of an execution no agent connected for
    /// authorizes nothing.
    pub async fn agent_overload(&self, id: &ExecutionId) -> Option<Protection> {
        self.awaited_stop(id, |state| get(state, id)).await
    }

    /// Whether the tracked agent of `id` still awaits the restore after
    /// `protection`, which its wrapper's wait holds: only a stop request or
    /// a restart in progress supersedes it, recorded or not.
    pub async fn restore_awaited(&self, id: &ExecutionId, protection: &Protection) -> bool {
        let protection = Some(protection.clone());
        self.awaited_stop(id, |_| protection).await.is_some()
    }

    /// The protection stop `stopped` reads, as [`awaited`] says for the
    /// tracked agent of `id`.
    async fn awaited_stop(
        &self,
        id: &ExecutionId,
        stopped: impl FnOnce(&State) -> Option<Protection>,
    ) -> Option<Protection> {
        // A stop the store could not record cancels it, as a recorded one
        // does.
        let superseded = (self.executions)
            .with_agent(id, |agent| agent.unrecorded_stop.is_some())
            .await;
        if superseded != Some(false) {
            return None;
        }
        let state = self.store.state();
        let recorded = crate::restarts::record::under_way(&state, id).map(|under_way| {
            let requested = stop_requests::get(&state, id).is_some();
            awaited(stopped(&state), requested, under_way.is_some())
        });
        recorded.unwrap_or_else(|error| {
            log!("stop of execution {id} unreadable: {error:#}");
            None
        })
    }

    pub async fn agent_was_overloaded(&self, id: &ExecutionId) -> bool {
        self.agent_overload(id).await.is_some()
    }

    /// Mark each of `executions` whose agent protection stopped while its
    /// wrapper waits to restore it.
    pub async fn annotate_stops(&self, executions: &mut [crate::model::Execution]) {
        for execution in executions {
            execution.stopped = self.agent_overload(&execution.id).await;
        }
    }

    /// Record that `protection` stops the agent of `id`, chosen `between`
    /// turns when given, as [`insert`] decides. Whether it was recorded.
    pub async fn record_agent_stop(
        &self,
        id: &ExecutionId,
        protection: &Protection,
        between: Option<Between>,
    ) -> Result<bool> {
        let (execution, protection) = (id.to_owned(), protection.clone());
        self.store
            .write(move |tx| insert(tx, &execution, &protection, between))
            .await
            .context(Unrecorded)
    }

    /// Forget the stop of the agent of `id` and its turn state as it runs
    /// again, as [`resume`] does.
    pub async fn forget_resumed_stop(&self, id: &ExecutionId) -> Result<()> {
        let execution = id.to_owned();
        self.store
            .write(move |tx| {
                resume(tx, &execution);
                Ok(())
            })
            .await
    }

    /// Forget the stop of the agent of `id`, which its wrapper resumes for
    /// its restart, with its turn state, and record that the restart's
    /// options are applied.
    pub async fn resume_restarted(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
    ) -> Result<()> {
        let execution = id.to_owned();
        let follow_ups = (self.store)
            .write(move |tx| {
                resume(tx, &execution);
                let event = crate::restarts::decide::Event::Resume;
                crate::restarts::record::step(tx, &execution, &event)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// Forget the stop of the agent of `id`, as when it runs again or its
    /// restore is cancelled.
    pub async fn forget_agent_stop(&self, id: &ExecutionId) {
        let execution = id.to_owned();
        if let Err(error) = self
            .store
            .write(move |tx| {
                delete(tx, &execution);
                Ok(())
            })
            .await
        {
            log!("stop of execution {id} not forgotten: {error:#}");
        }
    }

    /// Send the stop recorded for the agent of `id` to its wrapper, unless
    /// something else stops it meanwhile, such as `shoal restart`, saving
    /// its `handoff` first, so a wrapper terminated before it reports the
    /// stop can still be resumed. A daemon update waits while the handoff
    /// awaits the wrapper's pause. A stop that another stop overtakes leaves
    /// the handoff to it.
    pub async fn deliver_stop(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        handoff: Handoff<'_>,
    ) -> Result<()> {
        let stopping = (self.executions)
            .with_agent(id, |agent| {
                anyhow::ensure!(agent.running(), "{} is already stopping", agent.name);
                Ok((agent.workspace_id.clone(), agent.tracked()))
            })
            .await
            .context("the agent disconnected")??;
        let saved = self.save_handoff(daemon, id, stopping, &handoff).await?;
        let sent = self
            .executions
            .with_agent(id, |agent| {
                if !agent.running() {
                    return Sent::Overtaken(agent.name.clone());
                }
                match agent.stop.send(true) {
                    Ok(()) => Sent::Delivered,
                    Err(_) => Sent::Disconnected,
                }
            })
            .await
            .unwrap_or(Sent::Disconnected);
        match sent {
            Sent::Delivered => Ok(()),
            Sent::Overtaken(name) => anyhow::bail!("{name} is already stopping"),
            Sent::Disconnected => {
                if saved {
                    self.discard_handoff(daemon, id).await;
                }
                anyhow::bail!("the agent disconnected")
            }
        }
    }

    /// Save the recovery `handoff` of the agent of `id`, which runs as
    /// `tracked` in `space`: whether it was saved, which a stop that does
    /// not require it goes without.
    async fn save_handoff(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        (space, tracked): (SpaceId, shoal_protocol::executions::TrackedAgent),
        handoff: &Handoff<'_>,
    ) -> Result<bool> {
        let id = id.clone();
        let record = Record {
            turn: handoff.turn,
            for_load: handoff.for_load,
            ..Record::new(&tracked, Some(handoff.cause), Stage::Stopping, None)
        };
        let saved = self.write_saved(daemon, move |tx| {
            let follow_ups = rows::save_agent(tx, (&space, &id), record, None, UnixTime::now())?;
            Ok(((), follow_ups))
        });
        match saved.await.context("save the agent's recovery record") {
            Ok(()) => Ok(true),
            Err(error) if handoff.required => Err(error),
            Err(error) => {
                log!("recovery handoff not saved: {error:#}");
                Ok(false)
            }
        }
    }

    /// Remove the recovery handoff of a stop of `id` that could not be
    /// delivered.
    async fn discard_handoff(&self, daemon: &dyn crate::daemon::Daemon, id: &ExecutionId) {
        let id = id.clone();
        let discarded = self.write_saved(daemon, move |tx| rows::discard_undelivered(tx, &id));
        if let Err(error) = discarded.await {
            log!("unused recovery handoff not removed: {error:#}");
        }
    }

    /// Restore the protection stop of an agent whose wrapper reattached
    /// while waiting for its automatic restore. A restart continues without
    /// the request that asked for it, which ended with the previous daemon:
    /// as the restart the daemon recorded and began says, or else in a new
    /// wrapper.
    pub async fn await_agent_restore(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        protection: Protection,
    ) {
        if protection.is_restart() {
            self.continue_reattached_restart(daemon, id).await;
            return;
        }
        let execution = id.to_owned();
        let recorded = (self.store)
            .write(move |tx| {
                set(tx, &execution, &protection);
                Ok(())
            })
            .await;
        if let Err(error) = recorded {
            log!("stop of reattached execution {id} not recorded: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests;
