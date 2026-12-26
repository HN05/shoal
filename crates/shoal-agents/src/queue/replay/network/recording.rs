//! The network a replay of several machines runs, from what each machine's
//! store recorded: each machine's own work, the pooled work any of them
//! claimed, and when each repository's default branch moved.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use shoal_daemon_base::run_usage::{RecordedRun, RunKey};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{placement::snapshot::SeedDelay, time::UnixTime};

use super::{Network, NetworkMachine, PooledArrival, seeds};
use crate::queue::replay::{
    Arrival, Cpu, Memory,
    recording::{self, LeftOut, Recorded},
    seeds::SeedRun,
};
use crate::queue::waits::WaitKind;

/// What one machine's store recorded, with what the store does not.
#[derive(Debug, Clone)]
pub struct MachineRecorded {
    pub name: String,
    pub always_on: bool,
    pub memory: Memory,
    pub cpu: Cpu,
    pub recorded: Recorded,
    /// The origin of each of its repositories.
    pub origins: HashMap<RepositoryId, String>,
}

/// The network of `machines`, and the waits each machine's recording
/// leaves out, by its name. Every CI job counts as pooled, since a machine
/// of a network reports its jobs to the hub's pool; a start counts where
/// its wait recorded that its machine claimed it there.
pub fn network(machines: Vec<MachineRecorded>) -> (Network, BTreeMap<String, LeftOut>) {
    let moves = moves(&machines);
    let mut network = Network {
        machines: Vec::new(),
        pooled: Vec::new(),
        moves: HashMap::new(),
    };
    let mut left_out = BTreeMap::new();
    let Some(start) = first_wait(&machines) else {
        return (network, left_out);
    };
    for machine in machines {
        let (built, pooled, left) = split(machine, &moves, start);
        left_out.insert(built.name.clone(), left);
        network.machines.push(built);
        network.pooled.extend(pooled);
    }
    network.moves = moves;
    (network, left_out)
}

/// The network's machine of `machine`, with the runs of its seed builds
/// before `start`, where the replay of every machine begins; the pooled
/// work it claimed; and the waits its recording leaves out, where each
/// origin's default branch moved as `moves` says.
fn split(
    machine: MachineRecorded,
    moves: &HashMap<String, Vec<UnixTime>>,
    start: UnixTime,
) -> (NetworkMachine, Vec<PooledArrival>, LeftOut) {
    let seed_runs = seed_runs(&machine.recorded.runs);
    let runs_jobs = job_origins(&machine);
    let origins = machine.origins;
    let (mut recording, left_out) =
        recording::recording_at(machine.recorded, machine.memory, machine.cpu, start);
    let (claimed, own): (Vec<_>, Vec<_>) =
        (recording.arrivals.into_iter()).partition(|arrival| claimed(arrival, &origins));
    recording.arrivals = own;
    let recorded_seed = |arrival: &Arrival| {
        let repository = arrival.repository.as_ref()?;
        let moves = moves.get(origins.get(repository)?)?;
        seeds::seed_delay(seed_runs.get(repository)?, moves, arrival.started_at)
    };
    let pooled = (claimed.into_iter())
        .filter_map(|arrival| {
            let seed_delay = recorded_seed(&arrival);
            pooled_arrival(&machine.name, arrival, &origins, seed_delay)
        })
        .collect();
    let built = NetworkMachine {
        name: machine.name,
        always_on: machine.always_on,
        recording,
        repositories: origins
            .into_iter()
            .map(|(id, origin)| (origin, id))
            .collect(),
        runs_jobs,
        seed_runs: before(seed_runs, start),
    };
    (built, pooled, left_out)
}

/// When the earliest wait of any of `machines` was queued, of those its
/// store keeps or its runs stand in for, where the replay of each begins;
/// none without any.
fn first_wait(machines: &[MachineRecorded]) -> Option<UnixTime> {
    (machines.iter())
        .flat_map(|machine| machine.recorded.starts())
        .map(|started| started.wait.queued_at)
        .min()
}

/// Whether `arrival` waited in the hub's pool: a CI job, or a start its
/// machine claimed there, of a repository whose origin `origins` holds.
fn claimed(arrival: &Arrival, origins: &HashMap<RepositoryId, String>) -> bool {
    let pooled = arrival.pooled || arrival.kind == WaitKind::Job;
    pooled && (arrival.repository.as_ref()).is_some_and(|id| origins.contains_key(id))
}

/// The pooled task `arrival`, which the machine `name` ran with its seed
/// `seed_delay` behind, as every machine of the network may take it.
fn pooled_arrival(
    name: &str,
    arrival: Arrival,
    origins: &HashMap<RepositoryId, String>,
    seed_delay: Option<SeedDelay>,
) -> Option<PooledArrival> {
    let origin = origins.get(arrival.repository.as_ref()?)?.clone();
    let behind = seed_delay.map_or(Duration::ZERO, SeedDelay::duration);
    let from_current_seed = (arrival.kind == WaitKind::Job)
        .then(|| arrival.runs_for.map(|ran| ran.saturating_sub(behind)))
        .flatten();
    Some(PooledArrival {
        arrival: Arrival {
            id: format!("{name}/{}", arrival.id).into(),
            ..arrival
        },
        origin,
        from_current_seed,
    })
}

/// When each origin's default branch moved, as the machines' seed builds
/// show it.
fn moves(machines: &[MachineRecorded]) -> HashMap<String, Vec<UnixTime>> {
    let mut requests: HashMap<String, Vec<UnixTime>> = HashMap::new();
    for machine in machines {
        for (repository, at) in &machine.recorded.seed_requests {
            if let Some(origin) = machine.origins.get(repository) {
                requests.entry(origin.clone()).or_default().push(*at);
            }
        }
    }
    (requests.into_iter())
        .map(|(origin, requests)| (origin, seeds::moves(requests)))
        .collect()
}

/// The whole runs of each repository's seed builds among `runs`, whatever
/// cache each warmed.
fn seed_runs(runs: &[RecordedRun]) -> HashMap<RepositoryId, Vec<SeedRun>> {
    let mut seeds: HashMap<RepositoryId, Vec<SeedRun>> = HashMap::new();
    let whole =
        (runs.iter()).filter(|run| matches!(run.key, RunKey::SeedBuild { .. }) && run.usage.whole);
    for run in whole {
        let runs = seeds.entry(run.repository.clone()).or_default();
        runs.push(SeedRun::ended(
            recording::run_start(run),
            run.usage.ended_at,
        ));
    }
    seeds
}

/// The origins whose CI jobs the runner of `machine` ran.
fn job_origins(machine: &MachineRecorded) -> HashSet<String> {
    (machine.recorded.runs.iter())
        .filter(|run| matches!(run.key, RunKey::CiJob { .. }))
        .filter_map(|run| machine.origins.get(&run.repository).cloned())
        .collect()
}

/// The runs of `seed_runs` that started before `start`, which the replay
/// does not run again.
fn before(
    seed_runs: HashMap<RepositoryId, Vec<SeedRun>>,
    start: UnixTime,
) -> HashMap<RepositoryId, Vec<SeedRun>> {
    (seed_runs.into_iter())
        .map(|(repository, runs)| {
            let runs = runs.into_iter().filter(|run| run.start() < start);
            (repository, runs.collect())
        })
        .collect()
}

#[cfg(test)]
mod tests;
