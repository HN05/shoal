//! A replay of several machines' recorded work, whose pooled starts and CI
//! jobs the hub's placement and bid arbitration place again, while each
//! machine's seed falls behind as the default branch moves and its seed
//! builds run. `docs/design/queue.md#pooled-work-across-machines` says
//! what it models.
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde::Serialize;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::time::UnixTime;
use shoal_schedule::ranking::Ranking;

use super::seeds::{self, SeedRun};
use super::{Arrival, Estimates, Recording, STEP, estimator::Estimator, machine::Machine};
use crate::queue::waits::WaitKind;
use hub::Hub;

mod hub;
pub mod recording;
pub mod report;

pub use report::{Comparison, NetworkReport, PooledStats};

/// Several machines' recorded work, and when each repository's default
/// branch moved.
#[derive(Debug, Clone)]
pub struct Network {
    pub machines: Vec<NetworkMachine>,
    /// The starts and CI jobs that waited in the hub's pool.
    pub pooled: Vec<PooledArrival>,
    /// When each origin's default branch moved, the earliest first.
    pub moves: HashMap<String, Vec<UnixTime>>,
}

/// A machine of the network, with the work that was its own to run.
#[derive(Debug, Clone)]
pub struct NetworkMachine {
    pub name: String,
    pub always_on: bool,
    /// Its own work, which no other machine could have run.
    pub recording: Recording,
    /// Its repositories, by their origin.
    pub repositories: HashMap<String, RepositoryId>,
    /// The origins whose CI jobs its runner runs.
    pub runs_jobs: HashSet<String>,
    /// The runs of each repository's seed build that ended before the first
    /// arrival.
    pub seed_runs: HashMap<RepositoryId, Vec<SeedRun>>,
}

impl NetworkMachine {
    /// Whether it takes `pooled`: a start of a repository it has, or a CI
    /// job its runner runs.
    fn takes(&self, pooled: &PooledArrival) -> bool {
        match pooled.arrival.kind {
            WaitKind::Job => self.runs_jobs.contains(&pooled.origin),
            _ => self.repositories.contains_key(&pooled.origin),
        }
    }

    /// `pooled` as it arrives here, in this machine's repository of its
    /// origin.
    fn arrival_of(&self, pooled: &PooledArrival) -> Arrival {
        let mut arrival = pooled.arrival.clone();
        let repository = self.repositories.get(&pooled.origin).cloned();
        if let (Some(run), Some(repository)) = (arrival.run.as_mut(), repository.as_ref()) {
            run.repository = repository.clone();
        }
        arrival.repository = repository;
        arrival
    }
}

/// A start or CI job that waited in the hub's pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PooledArrival {
    pub arrival: Arrival,
    /// The origin of its repository.
    pub origin: String,
    /// How long a CI job runs from a current seed: what its recorded run
    /// took less its machine's seed delay as it started. None for a start,
    /// whose agent runs as long wherever it starts.
    pub from_current_seed: Option<Duration>,
}

/// What the hub's placement reads of each machine's seeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    /// `balanced`, as the hub runs it.
    Balanced,
    /// `balanced` while no machine tells its seed delay, which ranks every
    /// machine alike at the seed delay stage and never extends a bid window.
    WithoutSeedDelay,
}

impl Policy {
    pub const ALL: [Self; 2] = [Self::Balanced, Self::WithoutSeedDelay];
}

/// Replay `network` under each policy, with work counted at `estimates`,
/// until nothing is left to happen or `horizon` after the last arrival.
pub fn compare(network: &Network, horizon: Duration, estimates: Estimates) -> Comparison {
    let policies = (Policy::ALL.into_iter())
        .map(|policy| (policy, replay(network, policy, horizon, estimates)))
        .collect();
    Comparison { policies }
}

/// Replay `network` with the hub placing its pooled work under `policy`.
pub fn replay(
    network: &Network,
    policy: Policy,
    horizon: Duration,
    estimates: Estimates,
) -> NetworkReport {
    let Some((first, last)) = span(network) else {
        return NetworkReport::default();
    };
    let mut machines: Vec<Machine> = (network.machines.iter())
        .map(|machine| replayed(machine, estimates, first))
        .collect();
    let mut hub = Hub::new(network, policy);
    let mut now = first;
    while !(hub.settled() && machines.iter().all(Machine::settled)) && now <= last + horizon {
        hub.offer(&mut machines, now);
        for machine in &mut machines {
            machine.step(&Ranking, STEP);
        }
        now = now + STEP;
        hub.follow(&mut machines, now);
    }
    hub.report(machines)
}

/// The first and last arrival of `network`'s work, none without any.
fn span(network: &Network) -> Option<(UnixTime, UnixTime)> {
    let own = (network.machines.iter()).flat_map(|machine| &machine.recording.arrivals);
    let pooled = network.pooled.iter().map(|pooled| &pooled.arrival);
    let times: Vec<UnixTime> = own.chain(pooled).map(|arrival| arrival.at).collect();
    Some((*times.iter().min()?, *times.iter().max()?))
}

/// The simulated machine of `machine`, from `start`.
fn replayed(machine: &NetworkMachine, estimates: Estimates, start: UnixTime) -> Machine {
    let recording = &machine.recording;
    let mut arrivals = recording.arrivals.clone();
    arrivals.sort_by_key(|arrival| arrival.at);
    let estimator = Estimator::new(estimates, recording.history.clone());
    let memory = (recording.memory, recording.outside.clone());
    let settings = (recording.cpu, recording.load);
    Machine::new(memory, settings, arrivals, estimator, start)
}

/// The entry of the pooled task `pooled` on every machine.
fn entry(pooled: &PooledArrival) -> &QueueEntryId {
    &pooled.arrival.id
}

#[cfg(test)]
mod tests;
