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

#[derive(Debug, Clone)]
pub struct Network {
    pub machines: Vec<NetworkMachine>,
    pub pooled: Vec<PooledArrival>,
    pub moves: HashMap<String, Vec<UnixTime>>,
}

#[derive(Debug, Clone)]
pub struct NetworkMachine {
    pub name: String,
    pub always_on: bool,
    pub recording: Recording,
    pub repositories: HashMap<String, RepositoryId>,
    pub runs_jobs: HashSet<String>,
    pub seed_runs: HashMap<RepositoryId, Vec<SeedRun>>,
}

impl NetworkMachine {
    fn takes(&self, pooled: &PooledArrival) -> bool {
        match pooled.arrival.kind {
            WaitKind::Job => self.runs_jobs.contains(&pooled.origin),
            _ => self.repositories.contains_key(&pooled.origin),
        }
    }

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PooledArrival {
    pub arrival: Arrival,
    pub origin: String,
    /// What its recorded run took less its machine's seed delay as it started.
    /// `None` for a start, whose agent runs as long wherever it starts.
    pub from_current_seed: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    Balanced,
    WithoutSeedDelay,
}

impl Policy {
    pub const ALL: [Self; 2] = [Self::Balanced, Self::WithoutSeedDelay];
}

pub fn compare(network: &Network, horizon: Duration, estimates: Estimates) -> Comparison {
    let policies = (Policy::ALL.into_iter())
        .map(|policy| (policy, replay(network, policy, horizon, estimates)))
        .collect();
    Comparison { policies }
}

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

fn span(network: &Network) -> Option<(UnixTime, UnixTime)> {
    let own = (network.machines.iter()).flat_map(|machine| &machine.recording.arrivals);
    let pooled = network.pooled.iter().map(|pooled| &pooled.arrival);
    let times: Vec<UnixTime> = own.chain(pooled).map(|arrival| arrival.at).collect();
    Some((*times.iter().min()?, *times.iter().max()?))
}

fn replayed(machine: &NetworkMachine, estimates: Estimates, start: UnixTime) -> Machine {
    let recording = &machine.recording;
    let mut arrivals = recording.arrivals.clone();
    arrivals.sort_by_key(|arrival| arrival.at);
    let estimator = Estimator::new(estimates, recording.history.clone());
    let memory = (recording.memory, recording.outside.clone());
    let settings = (recording.cpu, recording.load);
    Machine::new(memory, settings, arrivals, estimator, start)
}

fn entry(pooled: &PooledArrival) -> &QueueEntryId {
    &pooled.arrival.id
}

#[cfg(test)]
mod tests;
