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
use crate::state::QueueKind;
use crate::state::QueueState;
use crate::state::{BlockerKind, ExecutionState, WorkspaceState};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

/// One used slot.
pub struct Slot {
    /// The repository of its space; none for a chat without one, whose
    /// slot counts toward the machine's limit alone.
    pub repository: Option<RepositoryId>,
    pub activity: Activity,
}

/// What the store records toward used slots, read in one pass.
struct PersistedSlots {
    /// Each space that is not done, by ID, with its repository ID; none
    /// for a chat without one.
    open: HashMap<SpaceId, Option<RepositoryId>>,
    /// Executions whose state is unknown, other than CI jobs' runners:
    /// agents that may still run.
    unknown: Vec<UnknownExecution>,
    /// Queue entries that are starting, and launches admitted at once whose
    /// workspace's setup runs with nothing else holding them.
    starting: Vec<StartingEntry>,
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
fn persisted_slots(db: &rusqlite::Connection, records: &dyn Records) -> Result<PersistedSlots> {
    let open = (shoal_store::spaces::all_facts(db)?.into_iter())
        .filter(|space| !space.done)
        .map(|space| (space.id, space.repository))
        .collect();
    let jobs = records.jobs().recorded_job_workspaces(db)?;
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
            "SELECT repository_id,space_id,seen_at,execution_id,mode FROM agent_queue
             WHERE (state=?1 OR (state=?3 AND kind=?4 AND starts_at_once=1
                AND space_id IN (SELECT id FROM workspaces WHERE state!=?5)
                AND EXISTS (SELECT 1 FROM agent_queue_blockers b
                    WHERE b.entry_id=agent_queue.id AND b.kind=?6)
                AND NOT EXISTS (SELECT 1 FROM agent_queue_blockers b
                    WHERE b.entry_id=agent_queue.id AND b.kind!=?6)))
                AND kind!=?2",
        )?
        .query_map(
            params![
                QueueState::Starting,
                QueueKind::Job,
                QueueState::Queued,
                QueueKind::Launch,
                WorkspaceState::Failed,
                BlockerKind::Setup
            ],
            |row| {
                Ok(StartingEntry {
                    repository: row.get("repository_id")?,
                    space: row.get("space_id")?,
                    seen_at: row.get("seen_at")?,
                    execution: row.get("execution_id")?,
                    mode: row.get("mode")?,
                })
            },
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(PersistedSlots {
        open,
        unknown,
        starting,
    })
}

impl Agents {
    /// The used slots. Each agent in a space that is not done uses one while it
    /// runs, awaits reattachment or waits for resume, except the `dormant` ones
    /// whose restore waits for an update. Each starting launch uses one until
    /// its agent registers, and so does one a pool claim or `--now` admitted
    /// at once until its workspace's setup and post-setup hook let it go, so
    /// no other work takes its slot meanwhile. One whose setup failed, or that
    /// other work holds, holds none, so it keeps nothing else from starting. An admitted restore starts in its agent's slot, and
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
        for space in open.keys() {
            for execution in crate::execution::recovery::agent_records(&self.paths, space)? {
                agents
                    .entry(execution)
                    .or_insert_with(|| stopped(space.clone()));
            }
        }
        agents.retain(|execution, _| !dormant.contains(execution) && !light.execution(execution));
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
        let mut slots: Vec<Slot> = agents
            .into_values()
            .filter_map(|(space, activity)| {
                Some(Slot {
                    repository: open.get(&space)?.clone(),
                    activity,
                })
            })
            .collect();
        for launch in launches {
            if (launch.space.as_ref()).is_none_or(|space| open.contains_key(space)) {
                slots.push(Slot {
                    repository: launch.repository,
                    activity: starting_since(launch.seen_at),
                });
            }
        }
        Ok(slots)
    }
}
