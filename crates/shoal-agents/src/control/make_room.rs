//! A woken agent reports no idle turn until it has worked one, so it finishes
//! that turn before it can sleep for room again.
use shoal_ids::{
    execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::{agent_ends::EndCause, priority::Priority};
use std::collections::{HashMap, HashSet};

use anyhow::Result;

use super::{
    Protection, ProtectionExt,
    idle_stop::{Candidate, Chosen},
};
use crate::Agents;
use crate::config::MachineLimit;
use crate::daemon::Daemon;
use crate::engagement::FLOOR;
use crate::model::{HeldBy, QueueEntry};
use crate::queue::state::Displaced;
use crate::state::QueueState;
use crate::time::UnixTime;
use crate::turns::Turn;

struct Waiting {
    priority: Priority,
    repository: Option<RepositoryId>,
}

struct Sleeper<'a> {
    candidate: &'a Candidate,
    repository: Option<RepositoryId>,
    /// An agent of a done space holds none.
    holds_slot: bool,
    priority: Priority,
}

impl Sleeper<'_> {
    fn serves(&self, entry: &Waiting) -> bool {
        let repository = entry.repository.as_ref();
        let frees = self.holds_slot
            && repository.is_none_or(|repository| self.repository.as_ref() == Some(repository));
        self.priority <= entry.priority && frees
    }
}

impl Agents {
    /// Returns the displacements it read, which the sweep acknowledges once it
    /// asked for the sleeps.
    pub async fn make_room(
        &self,
        daemon: &dyn Daemon,
        candidates: &[Candidate],
        chosen: &HashMap<ExecutionId, Chosen>,
        now: UnixTime,
    ) -> Result<(HashMap<ExecutionId, Chosen>, Displaced)> {
        let (claims, entries) = self.displacements_and_entries(daemon).await?;
        let live: HashSet<QueueEntryId> = entries.iter().map(|entry| entry.id.clone()).collect();
        let mut room = (self.displaced_sleepers(daemon, chosen, (&claims, &live))).await?;
        let waiting = self.waiting_for_slots(entries);
        if waiting.is_empty() {
            return Ok((room, claims));
        }
        let taken: HashSet<&ExecutionId> = chosen.keys().chain(room.keys()).collect();
        let mut sleepers = self.sleepers(daemon, candidates, &taken, now).await?;
        for entry in &waiting {
            let Some(index) = sleepers.iter().position(|sleeper| sleeper.serves(entry)) else {
                continue;
            };
            let sleeper = sleepers.remove(index);
            let candidate = sleeper.candidate;
            room.insert(candidate.execution.clone(), making_room(candidate));
        }
        Ok((room, claims))
    }

    pub fn agents_displaced(&self) -> tokio::sync::futures::Notified<'_> {
        self.agent_queue.agents_displaced()
    }

    /// Reads both under the admission gate: no pass may displace an agent for
    /// an entry queued after one read, or grant a claim after the other, in
    /// between. A sweep with none to read claims no gate, which writes the
    /// store; a pass that displaces an agent after the check wakes the sweep
    /// again.
    async fn displacements_and_entries(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<(Displaced, Vec<QueueEntry>)> {
        if !self.agent_queue.any_displaced() {
            return Ok((Displaced::default(), self.queue_entries(daemon).await?));
        }
        let _gate = self.claim_admission().await?;
        let claims = self.agent_queue.displaced_agents();
        let entries = self.queue_entries(daemon).await?;
        Ok((claims, entries))
    }

    /// Leaves out an agent the user has engaged with since, or below which an
    /// agent has started running. The sweep acknowledges every displacement it
    /// read, so an agent it leaves awake waits for a pass to displace it again.
    /// It reads the idle agents after the displacements, as the sweep's own
    /// read may predate the pass that found an agent idle.
    async fn displaced_sleepers(
        &self,
        daemon: &dyn Daemon,
        chosen: &HashMap<ExecutionId, Chosen>,
        (claims, live): (&Displaced, &HashSet<QueueEntryId>),
    ) -> Result<HashMap<ExecutionId, Chosen>> {
        if claims.agents.is_empty() {
            return Ok(HashMap::new());
        }
        let candidates = self
            .idle_candidates(daemon, &self.reported_turns().await?)
            .await?;
        let lives = |id: &QueueEntryId| live.contains(id) || self.agent_queue.oneshot_lives(id);
        let stands =
            |claimants: &Vec<QueueEntryId>| claim_stands(claimants, (&claims.admitted, &lives));
        let displaced: Vec<&Candidate> = (candidates.iter())
            .filter(|candidate| !chosen.contains_key(&candidate.execution))
            .filter(|candidate| {
                (claims.agents.get(&candidate.execution))
                    .is_some_and(|passes| passes.iter().any(stands))
            })
            .collect();
        let mut room = HashMap::new();
        if displaced.is_empty() {
            return Ok(room);
        }
        let turns: HashMap<ExecutionId, Turn> = (candidates.iter())
            .map(|candidate| (candidate.execution.clone(), candidate.turn))
            .collect();
        let order = self.stop_order(daemon, &turns).await;
        for candidate in displaced {
            let stop =
                (order.stops().iter()).find(|stop| stop.agent() == Some(&candidate.execution));
            let alone = stop.is_some_and(|stop| order.with_agents_below(stop).len() == 1);
            if alone && !self.engaged(&candidate.workspace_id) {
                room.insert(candidate.execution.clone(), making_room(candidate));
            }
        }
        Ok(room)
    }

    fn waiting_for_slots(&self, entries: Vec<QueueEntry>) -> Vec<Waiting> {
        let slots = self.config.current().machine.max_heavy_agents != MachineLimit::Fixed(0);
        (entries.into_iter())
            .filter(|entry| entry.state == QueueState::Queued)
            .filter_map(|entry| {
                let repository = match entry.held_by().cloned()? {
                    HeldBy::RepositoryLimit => Some(entry.repository_id?),
                    HeldBy::MaxHeavyAgents if slots => None,
                    _ => return None,
                };
                let priority = entry.rank.map(|rank| rank.priority).unwrap_or_default();
                Some(Waiting {
                    priority,
                    repository,
                })
            })
            .collect()
    }

    async fn sleepers<'a>(
        &self,
        daemon: &dyn Daemon,
        candidates: &'a [Candidate],
        taken: &HashSet<&ExecutionId>,
        now: UnixTime,
    ) -> Result<Vec<Sleeper<'a>>> {
        let turns: HashMap<ExecutionId, Turn> = (candidates.iter())
            .map(|candidate| (candidate.execution.clone(), candidate.turn))
            .collect();
        let order = self.stop_order(daemon, &turns).await;
        let mut eligible = Vec::new();
        for stop in order.stops() {
            let Some(candidate) = (stop.agent()).and_then(|id| {
                candidates
                    .iter()
                    .find(|candidate| candidate.execution == *id)
            }) else {
                continue;
            };
            let settling = candidate.turn.since + FLOOR > now;
            let below = order.with_agents_below(stop).len() > 1;
            if taken.contains(&candidate.execution) || candidate.light || settling || below {
                continue;
            }
            if !self.engaged(&candidate.workspace_id) {
                eligible.push(candidate);
            }
        }
        let ids: Vec<SpaceId> = (eligible.iter())
            .map(|candidate| candidate.workspace_id.clone())
            .collect();
        let priorities: HashMap<SpaceId, Priority> = self
            .ranked_spaces(daemon, &ids)
            .await?
            .into_iter()
            .collect();
        let mut sleepers = Vec::new();
        for candidate in eligible {
            let space = daemon.spaces().space_by_id(&candidate.workspace_id).await?;
            sleepers.push(Sleeper {
                candidate,
                repository: space.repository_id().cloned(),
                holds_slot: !space.done(),
                priority: (priorities.get(&candidate.workspace_id).copied()).unwrap_or_default(),
            });
        }
        Ok(sleepers)
    }
}

/// Granted work never claims again, so no later pass can tell whether it needs
/// the agent's memory. Where waiting work was cancelled, the rest may fit
/// without that memory, which the next pass tells. Each pass that displaced an
/// agent stands on its own.
fn claim_stands(
    claimants: &[QueueEntryId],
    (admitted, lives): (&HashSet<QueueEntryId>, &impl Fn(&QueueEntryId) -> bool),
) -> bool {
    let granted = claimants.iter().any(|id| admitted.contains(id));
    granted || (!claimants.is_empty() && claimants.iter().all(lives))
}

fn making_room(candidate: &Candidate) -> Chosen {
    Chosen {
        protection: Protection::idle(EndCause::MakingRoom),
        turn: candidate.turn,
        interacted_at: candidate.interacted_at,
    }
}

#[cfg(test)]
mod tests;
