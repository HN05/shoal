use std::collections::{HashMap, HashSet};
use std::time::Duration;

use shoal_ids::{member_ids::MemberId, queue_entry_ids::QueueEntryId};
use shoal_protocol::{
    config::modes::ModeName,
    placement::{
        self,
        snapshot::{
            AgentStart, Capacity, Exclusive, Launches, Lifetime, Machine as Placed, Mode,
            Registered, Request, SeedDelay, Snapshot, Weight,
        },
    },
    repository::OriginKey,
    time::UnixTime,
};
use shoal_schedule::placement::pool::{Arbitration, Bid, arbitrate, arbitrate_job};

use super::report::{MachineReport, NetworkReport, Started};
use super::{Network, Policy, PooledArrival, entry, seeds};
use crate::queue::replay::machine::{Machine, PooledEvent};
use crate::queue::waits::WaitKind;

const AGENT: &str = "agent";

pub(super) struct Hub<'a> {
    network: &'a Network,
    policy: Policy,
    tasks: Vec<Task>,
    by_entry: HashMap<QueueEntryId, usize>,
}

#[derive(Debug, Clone, PartialEq)]
enum Task {
    Ahead,
    Untaken,
    Pooled {
        takers: Vec<usize>,
        window: Option<UnixTime>,
    },
    Granted {
        machine: usize,
        granted: Granted,
    },
    Started {
        machine: usize,
        granted: Granted,
        at: UnixTime,
        ended: Option<UnixTime>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Granted {
    seed_delay: Option<SeedDelay>,
    runs_for: Option<Duration>,
}

impl<'a> Hub<'a> {
    pub(super) fn new(network: &'a Network, policy: Policy) -> Self {
        let by_entry = (network.pooled.iter().enumerate())
            .map(|(index, pooled)| (entry(pooled).clone(), index))
            .collect();
        Self {
            network,
            policy,
            tasks: vec![Task::Ahead; network.pooled.len()],
            by_entry,
        }
    }

    pub(super) fn settled(&self) -> bool {
        (self.tasks.iter()).all(|task| matches!(task, Task::Untaken | Task::Started { .. }))
    }

    pub(super) fn offer(&mut self, machines: &mut [Machine], now: UnixTime) {
        for (index, pooled) in self.network.pooled.iter().enumerate() {
            if self.tasks[index] != Task::Ahead || pooled.arrival.at > now {
                continue;
            }
            let takers: Vec<usize> = (self.network.machines.iter().enumerate())
                .filter(|(_, machine)| machine.takes(pooled))
                .map(|(taker, _)| taker)
                .collect();
            let scarcity = takers.len().try_into().unwrap_or(u32::MAX);
            for &taker in &takers {
                let arrival = self.network.machines[taker].arrival_of(pooled);
                machines[taker].offer(arrival, scarcity);
            }
            self.tasks[index] = match takers.is_empty() {
                true => Task::Untaken,
                false => Task::Pooled {
                    takers,
                    window: None,
                },
            };
        }
    }

    pub(super) fn follow(&mut self, machines: &mut [Machine], now: UnixTime) {
        for (index, machine) in machines.iter_mut().enumerate() {
            for (id, event) in machine.take_pooled_events() {
                self.note(index, &id, event);
            }
        }
        let network = self.network;
        let delays = self.seed_delays(machines, now);
        let placed = self.placed(machines, &delays);
        let bids: Vec<_> = machines.iter().map(Machine::bids).collect();
        for index in 0..self.tasks.len() {
            let Task::Pooled { takers, window } = &mut self.tasks[index] else {
                continue;
            };
            let pooled = &network.pooled[index];
            let bids = bids_for(pooled, takers, (&bids, &placed));
            if bids.is_empty() {
                continue;
            }
            let opened = *window.get_or_insert(now);
            let elapsed = now.duration_since(opened);
            let winner = match winner(pooled, takers, (&bids, &placed), elapsed) {
                Decided::Waits => continue,
                Decided::Leaves => {
                    *window = None;
                    for &taker in &*takers {
                        machines[taker].lose(entry(pooled));
                    }
                    continue;
                }
                Decided::Grants(winner) => winner,
            };
            let takers = takers.clone();
            let seed_delay = delays[winner].get(&pooled.origin).copied().flatten();
            self.grant(machines, index, (winner, &takers), seed_delay);
        }
    }

    pub(super) fn report(&self, machines: Vec<Machine>) -> NetworkReport {
        let mut started: Vec<Started> = Vec::new();
        let mut pooled_on = vec![0; machines.len()];
        let mut unstarted: Vec<WaitKind> = Vec::new();
        for (task, pooled) in self.tasks.iter().zip(&self.network.pooled) {
            let kind = pooled.arrival.kind;
            let Task::Started {
                machine,
                granted,
                at,
                ended,
            } = task
            else {
                unstarted.push(kind);
                continue;
            };
            pooled_on[*machine] += 1;
            started.push(Started {
                kind,
                waited: at.duration_since(pooled.arrival.at),
                seed_delay: granted.seed_delay.map(SeedDelay::duration),
                ran: ended.map(|ended| ended.duration_since(*at)),
            });
        }
        let machines = (machines
            .into_iter()
            .zip(&self.network.machines)
            .zip(pooled_on))
        .map(|((replayed, machine), pooled)| {
            let own = replayed.report();
            (machine.name.clone(), MachineReport { pooled, own })
        })
        .collect();
        NetworkReport::of(&started, &unstarted, machines)
    }

    fn grant(
        &mut self,
        machines: &mut [Machine],
        index: usize,
        (winner, takers): (usize, &[usize]),
        seed_delay: Option<SeedDelay>,
    ) {
        let pooled = &self.network.pooled[index];
        let granted = Granted {
            seed_delay,
            runs_for: runs_for(pooled, seed_delay),
        };
        for &taker in takers {
            match taker == winner {
                true => machines[taker].grant(entry(pooled), granted.runs_for),
                false => machines[taker].withdraw(entry(pooled)),
            }
        }
        self.tasks[index] = Task::Granted {
            machine: winner,
            granted,
        };
    }

    fn note(&mut self, index: usize, id: &QueueEntryId, event: PooledEvent) {
        let Some(&task) = self.by_entry.get(id) else {
            return;
        };
        let task = &mut self.tasks[task];
        match (&mut *task, event) {
            (&mut Task::Granted { machine, granted }, PooledEvent::Started(at))
                if machine == index =>
            {
                *task = Task::Started {
                    machine,
                    granted,
                    at,
                    ended: None,
                };
            }
            (Task::Started { machine, ended, .. }, PooledEvent::Ended(at)) if *machine == index => {
                *ended = Some(at);
            }
            _ => {}
        }
    }

    fn seed_delays(
        &self,
        machines: &[Machine],
        now: UnixTime,
    ) -> Vec<HashMap<String, Option<SeedDelay>>> {
        (self.network.machines.iter().zip(machines))
            .map(|(machine, replayed)| {
                (machine.repositories.iter())
                    .map(|(origin, repository)| {
                        let mut runs =
                            (machine.seed_runs.get(repository).cloned()).unwrap_or_default();
                        runs.extend(replayed.seed_runs(repository));
                        let moves = self
                            .network
                            .moves
                            .get(origin)
                            .map_or(&[][..], Vec::as_slice);
                        (origin.clone(), seeds::seed_delay(&runs, moves, now))
                    })
                    .collect()
            })
            .collect()
    }

    fn placed(
        &self,
        machines: &[Machine],
        delays: &[HashMap<String, Option<SeedDelay>>],
    ) -> Vec<Placed> {
        let capacities: Vec<Capacity> = (machines.iter().zip(delays))
            .map(|(machine, delays)| Capacity {
                repositories: (delays.iter())
                    .map(|(origin, delay)| Registered {
                        origin: OriginKey::of(origin),
                        launches: launches(),
                        seed_delay: delay.filter(|_| self.policy == Policy::Balanced),
                        ..Registered::default()
                    })
                    .collect(),
                launches: launches(),
                ..machine.capacity()
            })
            .collect();
        (self.network.machines.iter().enumerate())
            .map(|(index, machine)| {
                let others = (capacities.iter().enumerate())
                    .filter(|(other, _)| *other != index)
                    .map(|(_, capacity)| capacity);
                Placed {
                    id: member(&machine.name),
                    name: machine.name.clone(),
                    always_on: machine.always_on,
                    exclusive: Exclusive::among(&capacities[index], others),
                    capacity: Some(capacities[index].clone()),
                    speed: None,
                }
            })
            .collect()
    }
}

fn bids_for(
    pooled: &PooledArrival,
    takers: &[usize],
    (bids, placed): (&[HashSet<QueueEntryId>], &[Placed]),
) -> Vec<Bid> {
    (takers.iter())
        .filter_map(|&taker| {
            if !bids[taker].contains(entry(pooled)) {
                return None;
            }
            let capacity = placed[taker].capacity.clone()?;
            let origin = OriginKey::of(&pooled.origin);
            let seed_delay = (capacity.registered(&origin)).and_then(|r| r.seed_delay);
            Some(Bid {
                machine: placed[taker].id.clone(),
                capacity,
                seed_delay,
            })
        })
        .collect()
}

enum Decided {
    Waits,
    Leaves,
    Grants(usize),
}

fn winner(
    pooled: &PooledArrival,
    takers: &[usize],
    (bids, placed): (&[Bid], &[Placed]),
    elapsed: Duration,
) -> Decided {
    let snapshot = Snapshot {
        request: request(pooled),
        machines: takers.iter().map(|&taker| placed[taker].clone()).collect(),
    };
    let scarcity = takers.len().try_into().unwrap_or(u32::MAX);
    let arbitration = match pooled.arrival.kind {
        WaitKind::Job => arbitrate_job(
            &snapshot,
            bids,
            (scarcity, elapsed),
            placement::Policy::Balanced,
        ),
        _ => arbitrate(&snapshot, bids, scarcity, elapsed),
    };
    match arbitration {
        Arbitration::Wait => Decided::Waits,
        Arbitration::Leave => Decided::Leaves,
        Arbitration::Grant(member) => (placed.iter())
            .position(|machine| machine.id == member)
            .map_or(Decided::Leaves, Decided::Grants),
    }
}

/// A CI job runs as long as from a current seed plus the delay, which it
/// rebuilds; a start as its agent ran.
fn runs_for(pooled: &PooledArrival, seed_delay: Option<SeedDelay>) -> Option<Duration> {
    let behind = seed_delay.map_or(Duration::ZERO, SeedDelay::duration);
    match pooled.from_current_seed {
        Some(current) => Some(current + behind),
        None => pooled.arrival.runs_for,
    }
}

fn request(pooled: &PooledArrival) -> Request {
    let job = pooled.arrival.kind == WaitKind::Job;
    Request {
        origin: Some(OriginKey::of(&pooled.origin)),
        base: None,
        agent: (!job).then(AgentStart::default),
        lifetime: match job {
            true => Lifetime::Disposable,
            false => Lifetime::Lasting,
        },
        caller: member("the pool"),
        parent: None,
        skipped: Vec::new(),
        origin_elsewhere: false,
        caller_only: Vec::new(),
    }
}

fn launches() -> Launches {
    Launches {
        agents: vec![AGENT.to_owned()],
        default_agent: Some(AGENT.to_owned()),
        modes: vec![Mode {
            name: ModeName::DEFAULT.as_str().to_owned(),
            worktree: true,
            branch: true,
            repository: true,
            label: None,
            weight: Weight::Heavy,
            without_outputs: false,
        }],
    }
}

fn member(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}
