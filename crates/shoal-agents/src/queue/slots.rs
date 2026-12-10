//! The slots in use, counted from what the daemon already tracks, so a limit
//! applies however an agent started.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::params;

use super::weight::Light;
use crate::Agents;
use crate::capacity::Activity;
use crate::config::modes::ModeName;
use crate::daemon::Daemon;
use crate::daemon::Records;
use crate::execution::recovery::SavedKind;
use crate::queue::pooled::PoolClaim;
use crate::state::ExecutionState;
use crate::state::QueueKind;
use crate::state::QueueState;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

/// One used slot.
pub struct Slot {
    /// The repository of its space; none for a chat without one, whose
    /// slot counts toward the machine's limit alone.
    pub repository: Option<RepositoryId>,
    pub activity: Activity,
    /// The space of the pooled start the hub granted this machine, whose
    /// claim holds the slot until its launch starts.
    pub granted: Option<SpaceId>,
}

/// What the store records toward used slots, read in one pass.
struct PersistedSlots {
    /// Each space that is not done, by ID, with its repository ID; none
    /// for a chat without one.
    open: HashMap<SpaceId, Option<RepositoryId>>,
    /// Executions whose state is unknown, other than CI jobs' runners:
    /// agents that may still run.
    unknown: Vec<UnknownExecution>,
    /// Queue entries that are starting.
    starting: Vec<StartingEntry>,
    /// The executions of the stopped agents each space saved.
    stopped: Vec<(SpaceId, ExecutionId)>,
    /// The claims of pooled starts, which hold a slot from their bid until
    /// their launch starts.
    pool_claims: Vec<PoolClaim>,
    /// The spaces whose launch waits to start at once.
    waiting_at_once: HashSet<SpaceId>,
}

/// An execution in the unknown state.
struct UnknownExecution {
    id: ExecutionId,
    space: SpaceId,
}

/// A starting queue entry.
struct StartingEntry {
    /// Its space's repository; none for a chat without one.
    repository: Option<RepositoryId>,
    /// The space it starts in, once known.
    space: Option<SpaceId>,
    /// When its holder was last seen.
    seen_at: Option<UnixTime>,
    /// The execution a restore resumes; a launch has none.
    execution: Option<ExecutionId>,
    /// The mode a launch's agent starts in.
    mode: Option<ModeName>,
}

/// Read the spaces, executions and queue entries that slots are counted from.
fn persisted_slots(db: &shoal_store::Read<'_>, records: &dyn Records) -> Result<PersistedSlots> {
    let mut open = HashMap::new();
    for space in shoal_store::spaces::all_facts(db)? {
        if !records.spaces().space_done(db, &space.id)? {
            open.insert(space.id, space.repository);
        }
    }
    let jobs = records.jobs().recorded_job_workspaces(db.state());
    let mut unknown: Vec<UnknownExecution> = db
        .prepare("SELECT id,space_id FROM executions WHERE state=?1")?
        .query_map([ExecutionState::Unknown], |row| {
            Ok(UnknownExecution {
                id: row.get("id")?,
                space: row.get("space_id")?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    // A CI job's runner holds no agent's slot.
    unknown.retain(|execution| !jobs.contains(&execution.space));
    let starting = db
        .prepare(
            "SELECT repository_id,space_id,(SELECT record FROM queue_entries WHERE entry_id=agent_queue.id) AS record,execution_id FROM agent_queue
             WHERE state=?1 AND kind!=?2",
        )?
        .query_map(params![QueueState::Starting, QueueKind::Job], |row| {
            let record = super::store::record::of(row)?;
            Ok(StartingEntry {
                repository: row.get("repository_id")?,
                space: row.get("space_id")?,
                seen_at: record.seen_at,
                execution: row.get("execution_id")?,
                mode: record.mode,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let stopped = (crate::saved_agents::rows::by_space(db.state()).into_iter())
        .flat_map(|(space, files)| {
            (files.into_iter())
                .filter(|file| file.kind() == SavedKind::Stopped)
                .map(move |file| (space.clone(), file.execution))
        })
        .collect();
    Ok(PersistedSlots {
        open,
        unknown,
        starting,
        stopped,
        pool_claims: records.pool().pool_claims(db.state()),
        waiting_at_once: waiting_at_once(db)?,
    })
}

/// The spaces whose launch waits in the queue to start at once once its
/// preparation lets it.
fn waiting_at_once(db: &rusqlite::Connection) -> Result<HashSet<SpaceId>> {
    let waiting = db
        .prepare(
            "SELECT space_id,(SELECT record FROM queue_entries WHERE entry_id=agent_queue.id) AS record FROM agent_queue
             WHERE kind=?1 AND state=?2 AND space_id IS NOT NULL",
        )?
        .query_map(params![QueueKind::Launch, QueueState::Queued], |row| {
            Ok((row.get(0)?, super::store::record::of(row)?.starts_at_once))
        })?
        .collect::<rusqlite::Result<Vec<(SpaceId, bool)>>>()?;
    Ok((waiting.into_iter())
        .filter(|(_, at_once)| *at_once)
        .map(|(space, _)| space)
        .collect())
}

impl Agents {
    /// The used slots. Each agent in a space that is not done uses one while it
    /// runs, awaits reattachment or waits for resume, except the `dormant` ones
    /// whose restore waits for an update. Each starting launch uses one until
    /// its agent registers. An admitted restore starts in its agent's slot, and
    /// a last session's, which holds none, counts as a launch. Light agents and
    /// one-shot runs hold none.
    pub async fn occupied_slots(
        &self,
        daemon: &dyn Daemon,
        dormant: &HashSet<ExecutionId>,
        light: &Light,
    ) -> Result<Vec<Slot>> {
        let mut agents = self.agent_executions(daemon).await;
        let PersistedSlots {
            open,
            unknown,
            starting,
            stopped: saved,
            pool_claims,
            waiting_at_once,
        } = {
            let records = self.records.clone();
            (self.store)
                .read(move |db| persisted_slots(db, &*records))
                .await?
        };
        let now = UnixTime::now();
        let starting_since = |seen_at: Option<UnixTime>| {
            Activity::Starting(now.duration_since(seen_at.unwrap_or(now)))
        };
        let stopped = |space: SpaceId| (space, Activity::Stopped);
        for UnknownExecution { id, space } in unknown {
            agents.entry(id).or_insert_with(|| stopped(space));
        }
        for (space, execution) in saved {
            if open.contains_key(&space) {
                agents.entry(execution).or_insert_with(|| stopped(space));
            }
        }
        agents.retain(|execution, _| !dormant.contains(execution) && !light.execution(execution));
        let starting_spaces: Vec<SpaceId> = (starting.iter())
            .filter_map(|entry| entry.space.clone())
            .collect();
        let mut launches = Vec::new();
        for entry in starting {
            let repository = entry.repository.as_ref();
            if light.entry(entry.execution.as_ref(), repository, entry.mode.as_ref()) {
                continue;
            }
            match entry.execution.as_ref().and_then(|id| agents.get_mut(id)) {
                Some((_, activity)) => *activity = starting_since(entry.seen_at),
                None => launches.push(entry),
            }
        }
        let busy: HashSet<SpaceId> = (agents.values().map(|(space, _)| space.clone()))
            .chain(starting_spaces)
            .collect();
        let mut slots: Vec<Slot> = agents
            .into_values()
            .filter_map(|(space, activity)| {
                Some(Slot {
                    repository: open.get(&space)?.clone(),
                    activity,
                    granted: None,
                })
            })
            .collect();
        for launch in launches {
            if (launch.space.as_ref()).is_none_or(|space| open.contains_key(space)) {
                slots.push(Slot {
                    repository: launch.repository,
                    activity: starting_since(launch.seen_at),
                    granted: None,
                });
            }
        }
        slots.extend(claimed_slots(pool_claims, &waiting_at_once, busy, &open));
        Ok(slots)
    }
}

/// The slots the `claims` of pooled starts hold, where the spaces of
/// `waiting_at_once` have a launch that waits to start at once. A start
/// counts once: through its claim until its agent or starting entry, whose
/// spaces `busy` holds, takes the slot over. A claim whose space is `open`
/// here counts toward that space's repository. A bid's slot reserves an
/// agent's start, while a won start's is granted, which admission makes
/// room for.
fn claimed_slots(
    claims: Vec<PoolClaim>,
    waiting_at_once: &HashSet<SpaceId>,
    mut busy: HashSet<SpaceId>,
    open: &HashMap<SpaceId, Option<RepositoryId>>,
) -> Vec<Slot> {
    (claims.into_iter())
        .filter(|claim| claim.holds_slot(waiting_at_once) && busy.insert(claim.space.clone()))
        .map(|claim| {
            let won = claim.won();
            Slot {
                repository: (claim.repository)
                    .or_else(|| open.get(&claim.space).cloned().flatten()),
                activity: match won {
                    true => Activity::Granted,
                    false => Activity::Starting(std::time::Duration::ZERO),
                },
                granted: won.then_some(claim.space),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
