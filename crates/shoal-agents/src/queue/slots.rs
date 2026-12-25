use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::State;
use std::collections::{HashMap, HashSet};

use super::{reservations, weight::Light};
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

pub struct Slot {
    pub repository: Option<RepositoryId>,
    pub activity: Activity,
    /// The pooled start's claim holds the slot until its launch starts.
    pub granted: Option<SpaceId>,
}

struct PersistedSlots {
    open: HashMap<SpaceId, Option<RepositoryId>>,
    unknown: Vec<UnknownExecution>,
    starting: Vec<StartingEntry>,
    stopped: Vec<(SpaceId, ExecutionId)>,
    /// Each holds a slot from its bid until its launch starts.
    pool_claims: Vec<PoolClaim>,
    waiting_at_once: Vec<AtOnce>,
}

struct AtOnce {
    space: SpaceId,
    repository: Option<RepositoryId>,
    mode: Option<ModeName>,
}

struct UnknownExecution {
    id: ExecutionId,
    space: SpaceId,
}

struct StartingEntry {
    repository: Option<RepositoryId>,
    space: Option<SpaceId>,
    seen_at: Option<UnixTime>,
    execution: Option<ExecutionId>,
    mode: Option<ModeName>,
}

fn persisted_slots(state: &State, records: &dyn Records) -> PersistedSlots {
    let mut open = HashMap::new();
    for space in shoal_store::spaces::all_facts(state) {
        if !records.spaces().space_done(state, &space.id) {
            open.insert(space.id, space.repository);
        }
    }
    let jobs = records.jobs().recorded_job_spaces(state);
    let mut unknown: Vec<UnknownExecution> = (shoal_store::executions::all(state).into_iter())
        .filter(|execution| execution.state == ExecutionState::Unknown)
        .map(|execution| UnknownExecution {
            id: execution.id.clone(),
            space: execution.space_id.clone(),
        })
        .collect();
    unknown.retain(|execution| !jobs.contains(&execution.space));
    let starting = (super::store::record::entries(state).into_iter())
        .filter(|entry| entry.state() == QueueState::Starting && entry.kind() != QueueKind::Job)
        .map(|entry| StartingEntry {
            repository: entry.core.repository_id.clone(),
            space: entry.core.space_id.clone(),
            seen_at: entry.queued.entry().seen_at,
            execution: entry.core.execution().cloned(),
            mode: entry.queued.entry().mode.clone(),
        })
        .collect();
    let stopped = (crate::saved_agents::rows::by_space(state).into_iter())
        .flat_map(|(space, files)| {
            (files.into_iter())
                .filter(|file| file.kind() == SavedKind::Stopped)
                .map(move |file| (space.clone(), file.execution))
        })
        .collect();
    PersistedSlots {
        open,
        unknown,
        starting,
        stopped,
        pool_claims: records.pool().pool_claims(state),
        waiting_at_once: waiting_at_once(state, records),
    }
}

fn waiting_at_once(state: &State, records: &dyn Records) -> Vec<AtOnce> {
    reservations::immediate_launches(state, records)
        .filter(|reservation| !reservation.blocked())
        .map(|reservation| AtOnce {
            space: reservation.space.clone(),
            repository: reservation.entry.core.repository_id.clone(),
            mode: reservation.entry.queued.entry().mode.clone(),
        })
        .collect()
}

fn heavy_at_once(launches: Vec<AtOnce>, light: &Light) -> HashSet<SpaceId> {
    (launches.into_iter())
        .filter(|launch| !light.mode(launch.repository.as_ref(), launch.mode.as_ref()))
        .map(|launch| launch.space)
        .collect()
}

impl Agents {
    /// Each agent in a space that is not done uses one while it runs, awaits
    /// reattachment or waits for resume, except the `dormant` ones whose
    /// restore waits for an update. Each starting launch uses one until its
    /// agent registers. An admitted restore starts in its agent's slot, and a
    /// last session's, which holds none, counts as a launch. Light agents and
    /// one-shot runs hold none.
    pub async fn occupied_slots(
        &self,
        daemon: &dyn Daemon,
        dormant: &HashSet<ExecutionId>,
        light: &Light,
    ) -> Vec<Slot> {
        self.occupied_slots_at(daemon, dormant, light, UnixTime::now())
            .await
    }

    pub(super) async fn occupied_slots_at(
        &self,
        daemon: &dyn Daemon,
        dormant: &HashSet<ExecutionId>,
        light: &Light,
        now: UnixTime,
    ) -> Vec<Slot> {
        let mut agents = self.agent_executions(daemon).await;
        let PersistedSlots {
            open,
            unknown,
            starting,
            stopped: saved,
            pool_claims,
            waiting_at_once,
        } = persisted_slots(&self.store.state(), &*self.records);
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
        let waiting_at_once = heavy_at_once(waiting_at_once, light);
        slots.extend(claimed_slots(pool_claims, &waiting_at_once, busy, &open));
        slots
    }
}

/// A start counts once: through its claim until its agent or starting entry,
/// whose spaces `busy` holds, takes the slot over.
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
                activity: Activity::Pooled,
                granted: won.then_some(claim.space),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
