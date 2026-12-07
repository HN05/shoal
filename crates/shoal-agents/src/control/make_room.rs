//! Putting idle agents to sleep to make room for queued work: those the
//! admission pass displaced for higher-ranked work's memory, and those that
//! free a slot. `docs/design/agent-lifecycle.md` says which agents go. A woken agent reports
//! no idle turn until it has worked one, so it finishes that turn before it can
//! sleep for room again.
use shoal_ids::{
    execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::agent_ends::EndCause;
use shoal_schedule::priority::Priority;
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

/// A queued entry waiting for a slot of the machine, or of `repository`
/// when that repository's limit holds it, with its priority.
struct Waiting {
    priority: Priority,
    repository: Option<RepositoryId>,
}

/// An idle agent that may sleep to make room.
struct Sleeper<'a> {
    candidate: &'a Candidate,
    /// Its space's repository; none for a chat without one.
    repository: Option<RepositoryId>,
    /// Whether it holds a slot, which an agent of a done space does not.
    holds_slot: bool,
    priority: Priority,
}

impl Sleeper<'_> {
    /// Whether sleeping makes room for `entry`: its priority is no higher,
    /// and it frees a slot, of the entry's repository when that
    /// repository's limit holds it.
    fn serves(&self, entry: &Waiting) -> bool {
        let repository = entry.repository.as_ref();
        let frees = self.holds_slot
            && repository.is_none_or(|repository| self.repository.as_ref() == Some(repository));
        self.priority <= entry.priority && frees
    }
}

impl Agents {
    /// The idle agents, besides those already `chosen`, to put to sleep at
    /// `now` for queued work: those admission passes displaced, and for
    /// each entry waiting for a slot, in queue order, the lowest-ranked of
    /// the idle `candidates` that serves it. Returns them with the
    /// displacements it read, which the sweep acknowledges once it asked
    /// for the sleeps.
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

    /// Resolves once an admission pass displaced an idle agent, which the
    /// idle sweep then puts to sleep without waiting for its interval.
    pub fn agents_displaced(&self) -> tokio::sync::futures::Notified<'_> {
        self.agent_queue.agents_displaced()
    }

    /// Read the displacements admission passes left for the sweep, and the
    /// queue's entries, under the admission gate: no pass may displace an
    /// agent for an entry queued after one read, or grant a claim after the
    /// other, in between. A sweep with none to read claims no gate, which
    /// writes the store; a pass that displaces an agent after the check
    /// wakes the sweep again.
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

    /// The sleeps of the idle agents, besides those already `chosen`, that
    /// admission passes displaced since the last sweep, as `claims` holds
    /// them beside the entries `live` in the queue, leaving out one the
    /// user has engaged with since, or below which an agent has started
    /// running. The sweep acknowledges every displacement it read, so an
    /// agent it leaves awake waits for a pass to displace it again. It reads
    /// the idle agents after the displacements, as the sweep's own read may
    /// predate the pass that found an agent idle.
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
            if alone && !self.engaged(&candidate.workspace_id).await? {
                room.insert(candidate.execution.clone(), making_room(candidate));
            }
        }
        Ok(room)
    }

    /// The queued entries that a slot holds back, in queue order, leaving
    /// out those waiting for a machine slot where the machine has none,
    /// which no sleep frees.
    fn waiting_for_slots(&self, entries: Vec<QueueEntry>) -> Vec<Waiting> {
        let slots = self.config.current().machine.max_heavy_agents != MachineLimit::Fixed(0);
        (entries.into_iter())
            .filter(|entry| entry.state == QueueState::Queued)
            .filter_map(|entry| {
                let repository = match entry.held_by? {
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

    /// The `candidates` not already `taken` that may sleep for room at
    /// `now`, in stop order: heavy agents, a workspace's or a chat's, idle
    /// for the least wait, that the user is not engaged with and that no
    /// running agent works below.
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
            if !self.engaged(&candidate.workspace_id).await? {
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

/// Whether one pass's displacement still stands: admission granted one of
/// the `claimants` it made room for, among those `admitted`, or each of them
/// still `lives` in the queue. Granted work never claims again, so no later
/// pass can tell whether it needs the agent's memory. Where waiting work
/// was cancelled, the rest may fit without that memory, which the next
/// pass tells. Each pass that displaced an agent stands on its own.
fn claim_stands(
    claimants: &[QueueEntryId],
    (admitted, lives): (&HashSet<QueueEntryId>, &impl Fn(&QueueEntryId) -> bool),
) -> bool {
    let granted = claimants.iter().any(|id| admitted.contains(id));
    granted || (!claimants.is_empty() && claimants.iter().all(lives))
}

/// The sleep of `candidate` to make room for queued work.
fn making_room(candidate: &Candidate) -> Chosen {
    Chosen {
        protection: Protection::idle(EndCause::MakingRoom),
        turn: candidate.turn,
        interacted_at: candidate.interacted_at,
    }
}

#[cfg(test)]
mod tests;
