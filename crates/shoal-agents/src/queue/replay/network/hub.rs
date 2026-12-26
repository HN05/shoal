//! The hub of a replayed network: it offers each pooled task to the
//! machines that take it, collects their bids and grants each task as its
//! arbitration does.
use std::collections::HashMap;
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
use crate::queue::replay::machine::{Bidding, Machine, PooledEvent};
use crate::queue::waits::WaitKind;

/// The agent every replayed machine launches, by name.
const AGENT: &str = "agent";

/// The hub's pool as a replay runs it.
pub(super) struct Hub<'a> {
    network: &'a Network,
    policy: Policy,
    /// Where each of the network's pooled tasks stands, in its order.
    tasks: Vec<Task>,
    /// The index of each pooled task, by its entry.
    by_entry: HashMap<QueueEntryId, usize>,
}

/// Where a pooled task stands.
#[derive(Debug, Clone, PartialEq)]
enum Task {
    /// It has yet to arrive.
    Ahead,
    /// No machine takes it.
    Untaken,
    /// It waits for the bids of the machines that take it, by their
    /// index, whose window opened at the first bid.
    Pooled {
        takers: Vec<usize>,
        window: Option<UnixTime>,
    },
    /// The hub granted it a machine, where it runs as `granted` says.
    Granted { machine: usize, granted: Granted },
    /// It started on a machine at `at`, and ran whole by `ended`.
    Started {
        machine: usize,
        granted: Granted,
        at: UnixTime,
        ended: Option<UnixTime>,
    },
}

/// What a grant gave a pooled task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Granted {
    /// The seed delay of its machine as the hub granted it, none where that
    /// machine could not tell it.
    seed_delay: Option<SeedDelay>,
    /// How long it runs there, none for an agent that runs until the replay
    /// ends.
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

    /// Whether every pooled task started or stays where no machine takes
    /// it.
    pub(super) fn settled(&self) -> bool {
        (self.tasks.iter()).all(|task| matches!(task, Task::Untaken | Task::Started { .. }))
    }

    /// Offer each pooled task that arrives by `now` to the `machines` that
    /// take it.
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

    /// Note the pooled tasks the `machines` started or ended by `now`, and
    /// arbitrate the bids for the others.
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
            let Some(winner) = winner(pooled, takers, (&bids, &placed), now.duration_since(opened))
            else {
                continue;
            };
            let takers = takers.clone();
            let seed_delay = delays[winner].get(&pooled.origin).copied().flatten();
            self.grant(machines, index, (winner, &takers), seed_delay);
        }
    }

    /// The report of the replay that ran `machines`.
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

    /// Grant the pooled task at `index` to the machine `winner` among its
    /// `takers`, whose seed is `seed_delay` behind, and have the others
    /// drop their claims.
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

    /// Note that the pooled task `id` did `event` on the machine at
    /// `index`.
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

    /// How long until each machine's seed of each origin it has holds the
    /// tip at `now`, none where it cannot tell.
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

    /// Each machine as placement reads it: its room now, and the seed
    /// delays of `delays` the policy has it tell.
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

/// The bids of `takers` for `pooled`, in their order, from the bids each
/// machine holds and the machines as `placed` describes them.
fn bids_for(
    pooled: &PooledArrival,
    takers: &[usize],
    (bids, placed): (&[HashMap<QueueEntryId, Bidding>], &[Placed]),
) -> Vec<Bid> {
    (takers.iter())
        .filter_map(|&taker| {
            let bidding = bids[taker].get(entry(pooled))?;
            let capacity = placed[taker].capacity.clone()?;
            let origin = OriginKey::of(&pooled.origin);
            let seed_delay = (capacity.registered(&origin)).and_then(|r| r.seed_delay);
            Some(Bid {
                machine: placed[taker].id.clone(),
                capacity,
                displaces: bidding.displaces,
                seed_delay,
            })
        })
        .collect()
}

/// The index of the machine among `takers` that the hub grants `pooled`
/// to by `bids`, its window open for `elapsed`; none while it waits.
fn winner(
    pooled: &PooledArrival,
    takers: &[usize],
    (bids, placed): (&[Bid], &[Placed]),
    elapsed: Duration,
) -> Option<usize> {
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
    let Arbitration::Grant(member) = arbitration else {
        return None;
    };
    placed.iter().position(|machine| machine.id == member)
}

/// How long `pooled` runs on a machine whose seed is `seed_delay` behind:
/// a CI job as long as from a current seed plus that delay, which it
/// rebuilds; a start as its agent ran.
fn runs_for(pooled: &PooledArrival, seed_delay: Option<SeedDelay>) -> Option<Duration> {
    let behind = seed_delay.map_or(Duration::ZERO, SeedDelay::duration);
    match pooled.from_current_seed {
        Some(current) => Some(current + behind),
        None => pooled.arrival.runs_for,
    }
}

/// What the hub's placement reads of `pooled`: a CI job, disposable and
/// heavy, or a lasting start in the default mode, which makes a new
/// worktree from the seed. No machine counts as the caller of either.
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

/// What every replayed machine launches: its [`AGENT`], in the default
/// mode, which starts a heavy agent in a new worktree on a branch.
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

/// The member the machine named `name` joins the network as.
fn member(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}
