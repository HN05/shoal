//! The protection stops Shoal decides for agents, which the store keeps by
//! the execution that runs each, beside the turn state the agent reports;
//! the tracked agent only carries a stop to its wrapper.
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_store::Write;
use shoal_store::records::Json;
use std::collections::HashMap;

use super::{Protection, ProtectionExt, restart};
use crate::Agents;
use crate::execution::recovery::{Record, RecordExt as _, Stage};
use crate::executions::stop_requests;
use crate::log;
use crate::saved_agents::rows;
use crate::state::AgentState;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// Why protection stopped an agent, which its restore follows.
    pub StopRecord(StoredStop) in agent_stops.record;
    schema = crate::SCHEMA;
    samples = tests::samples();
}

/// What a stop's row keeps of its [`Protection`].
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredStop {
    cause: EndCause,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    between_turns: bool,
}

impl StoredStop {
    fn of(protection: &Protection) -> Json<StopRecord> {
        let Protection {
            cause,
            between_turns,
        } = protection.clone();
        Json::new(Self {
            cause,
            between_turns,
        })
    }

    fn protection(self) -> Protection {
        let Self {
            cause,
            between_turns,
        } = self;
        Protection {
            cause,
            between_turns,
        }
    }
}

/// The stop recorded for execution `id`.
pub fn get(db: &Connection, id: &ExecutionId) -> Result<Option<Protection>> {
    Ok(of_executions(db, std::slice::from_ref(id))?.remove(id))
}

/// The stop recorded for each of `executions` that has one.
pub fn of_executions(
    db: &Connection,
    executions: &[ExecutionId],
) -> Result<HashMap<ExecutionId, Protection>> {
    let ids = executions
        .iter()
        .map(ExecutionId::as_str)
        .collect::<Vec<_>>();
    Ok(db
        .prepare_cached(
            "SELECT execution_id,record FROM agent_stops
                WHERE execution_id IN (SELECT value FROM json_each(?1))",
        )?
        .query_map([serde_json::to_string(&ids)?], |row| {
            let record: Json<StopRecord> = row.get(1)?;
            Ok((row.get(0)?, record.into_inner().protection()))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Every recorded stop, by execution.
pub fn all(db: &Connection) -> Result<HashMap<ExecutionId, Protection>> {
    Ok(db
        .prepare("SELECT execution_id,record FROM agent_stops")?
        .query_map([], |row| {
            let record: Json<StopRecord> = row.get(1)?;
            Ok((row.get(0)?, record.into_inner().protection()))
        })?
        .collect::<rusqlite::Result<_>>()?)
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
fn still_between(db: &Connection, id: &ExecutionId, between: Between) -> Result<bool> {
    Ok(idle_in_turn(db, id, between)?
        && !crate::subagents::runs_one(db, id, UnixTime::now())?
        && match between.interacted {
            Some(interacted) => interacted_with(db, id)? == interacted,
            None => true,
        })
}

/// When the user last interacted with the agent of execution `id`.
fn interacted_with(db: &Connection, id: &ExecutionId) -> Result<Interacted> {
    let space: Option<SpaceId> = db
        .query_row("SELECT space_id FROM executions WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    let interacted = match space {
        Some(space) => crate::engagement::get(db, &space)?.interacted_at,
        None => None,
    };
    Ok(Interacted(interacted))
}

/// Whether the agent of execution `id` is still idle in the turn
/// generation `between` names.
fn idle_in_turn(db: &Connection, id: &ExecutionId, between: Between) -> Result<bool> {
    let Some((space, recorded)) = crate::turn_state::store::reported_by(db, id)? else {
        return Ok(false);
    };
    Ok(recorded.state == AgentState::Idle
        && crate::turn_state::store::turn(db, &space)? == between.turn)
}

/// Record that `protection` stops the agent of execution `id` at its
/// space's current turn generation, unless a stop of it is recorded
/// already, or one chosen `between` turns finds that no longer holds.
/// Whether it was recorded.
pub fn insert(
    db: &Write<'_>,
    id: &ExecutionId,
    protection: &Protection,
    between: Option<Between>,
) -> Result<bool> {
    if let Some(between) = between
        && !still_between(db, id, between)?
    {
        return Ok(false);
    }
    let inserted = db.execute(
        "INSERT INTO agent_stops(execution_id,record) VALUES (?1,?2)
         ON CONFLICT(execution_id) DO NOTHING",
        params![id, StoredStop::of(protection)],
    )?;
    Ok(inserted > 0)
}

/// Record that `protection` stopped the agent of execution `id`, as its
/// reattaching wrapper reports it, in place of the stop recorded before.
fn set(db: &Write<'_>, id: &ExecutionId, protection: &Protection) -> Result<()> {
    db.execute(
        "INSERT INTO agent_stops(execution_id,record) VALUES (?1,?2)
         ON CONFLICT(execution_id) DO UPDATE SET record=excluded.record",
        params![id, StoredStop::of(protection)],
    )?;
    Ok(())
}

/// Forget the stop recorded for execution `id`.
pub fn delete(db: &Write<'_>, id: &ExecutionId) -> Result<()> {
    db.execute("DELETE FROM agent_stops WHERE execution_id=?1", [id])?;
    Ok(())
}

/// Forget the stop of the agent of execution `id` as it runs again, with
/// the turn state it reported before, so nothing counts it idle in a turn
/// it ended before its stop until it reports its own; its space's turn
/// count continues.
fn resume(db: &Write<'_>, id: &ExecutionId) -> Result<()> {
    delete(db, id)?;
    db.execute("DELETE FROM space_agent_state WHERE execution_id=?1", [id])?;
    Ok(())
}

/// Whether a stop is recorded for execution `id`, which a report from it
/// that starts a turn defers to.
pub fn recorded(db: &Connection, id: &ExecutionId) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM agent_stops WHERE execution_id=?1)",
        [id],
        |row| row.get(0),
    )?)
}

impl Agents {
    /// The protection stop whose restore the tracked agent of `id` awaits:
    /// a stop request, as from `shoal stop` or a daemon shutdown, cancels
    /// it, and one of an execution no agent connected for authorizes
    /// nothing. A restart in progress owns the agent's stop, since a stop
    /// delivered before it refuses the restart, so a record beside it is
    /// one that lost and goes.
    pub async fn agent_overload(&self, id: &ExecutionId) -> Option<Protection> {
        // A stop the store could not record cancels it, as a recorded one
        // does.
        let superseded = (self.executions)
            .with_agent(id, |agent| {
                agent.restarts.current.is_some() || agent.unrecorded_stop.is_some()
            })
            .await;
        if superseded != Some(false) {
            return None;
        }
        let execution = id.to_owned();
        let recorded = self
            .store
            .read(move |db| match stop_requests::get(db, &execution)? {
                Some(_) => Ok(None),
                None => get(db, &execution),
            })
            .await;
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
        self.store.write(move |tx| resume(tx, &execution)).await
    }

    /// Forget the stop of the agent of `id`, as when it runs again or its
    /// restore is cancelled.
    pub async fn forget_agent_stop(&self, id: &ExecutionId) {
        let execution = id.to_owned();
        if let Err(error) = self.store.write(move |db| delete(db, &execution)).await {
            log!("stop of execution {id} not forgotten: {error:#}");
        }
    }

    /// Send the stop recorded for the agent of `id` to its wrapper, unless
    /// something else stops it meanwhile, such as `shoal restart`, saving
    /// its `handoff` first, so a wrapper terminated before it reports the
    /// stop can still be resumed, and holding back a daemon update until the
    /// wrapper's connection takes over. A stop that another stop overtakes
    /// leaves the handoff to it. Whether the handoff was saved.
    pub async fn deliver_stop(&self, id: &ExecutionId, handoff: Handoff<'_>) -> Result<bool> {
        let stopping = (self.executions)
            .with_agent(id, |agent| {
                anyhow::ensure!(
                    agent.running() && agent.restarts.current.is_none(),
                    "{} is already stopping",
                    agent.name
                );
                Ok((agent.workspace_id.clone(), agent.tracked()))
            })
            .await
            .context("the agent disconnected")??;
        let saved = self.save_handoff(id, stopping, &handoff).await?;
        let sent = self
            .executions
            .with_agent(id, |agent| {
                if !agent.running() || agent.restarts.current.is_some() {
                    return Sent::Overtaken(agent.name.clone());
                }
                // The monitor holds an operation, so no update can take the lock.
                agent.update_hold = self.gates.try_owned_operation();
                match agent.stop.send(true) {
                    Ok(()) => Sent::Delivered,
                    Err(_) => Sent::Disconnected,
                }
            })
            .await
            .unwrap_or(Sent::Disconnected);
        match sent {
            Sent::Delivered => Ok(saved),
            Sent::Overtaken(name) => anyhow::bail!("{name} is already stopping"),
            Sent::Disconnected => {
                if saved {
                    self.discard_handoff(id).await;
                }
                anyhow::bail!("the agent disconnected")
            }
        }
    }

    /// The restart the daemon recorded and began for the agent of `id`,
    /// which stays recorded until the agent's restore applies it, as the
    /// agent's wrapper continues it.
    async fn begun_restart(
        &self,
        id: &ExecutionId,
    ) -> Option<(
        crate::model::AgentRestart,
        shoal_store::operations::OperationId,
    )> {
        let execution = id.to_owned();
        let begun = (self.store)
            .read(move |tx| crate::restarts::record::begun(tx, &execution))
            .await;
        begun.unwrap_or_else(|error| {
            log!("recorded restart of execution {id} not read: {error:#}");
            None
        })
    }

    /// Save the recovery `handoff` of the agent of `id`, which runs as
    /// `tracked` in `space`: whether it was saved, which a stop that does
    /// not require it goes without.
    async fn save_handoff(
        &self,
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
        let saved = self.write_saved(move |tx| {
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
    async fn discard_handoff(&self, id: &ExecutionId) {
        let id = id.clone();
        let discarded = self.write_saved(move |tx| rows::discard_undelivered(tx, &id));
        if let Err(error) = discarded.await {
            log!("unused recovery handoff not removed: {error:#}");
        }
    }

    /// Restore the protection stop of an agent whose wrapper reattached
    /// while waiting for its automatic restore. A restart continues without
    /// the request that asked for it, which ended with the previous daemon:
    /// as the restart the daemon recorded and began says, or else in a new
    /// wrapper.
    pub async fn await_agent_restore(&self, id: &ExecutionId, protection: Protection) {
        if protection.is_restart() {
            let (restart, generation) = match self.begun_restart(id).await {
                Some((restart, generation)) => (restart, Some(generation)),
                None => Default::default(),
            };
            self.executions
                .with_agent(id, |agent| {
                    let restart =
                        restart::Restart::new(restart.in_place, restart.change, generation);
                    agent.restarts.current = Some(restart);
                })
                .await;
            return;
        }
        let execution = id.to_owned();
        let recorded = (self.store)
            .write(move |db| set(db, &execution, &protection))
            .await;
        if let Err(error) = recorded {
            log!("stop of reattached execution {id} not recorded: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests;
