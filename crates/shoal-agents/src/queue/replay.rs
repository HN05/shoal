use std::{collections::HashMap, time::Duration};

use serde::Serialize;
use shoal_daemon_base::run_usage::{Asked, RunHistory, RunKey};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    priority::Priority,
    rank::{Band, Tier},
    time::UnixTime,
};
use shoal_schedule::{exclusive::Need, ranking::Ranking, scheduler::Scheduler, warmth::Demand};

use super::waits::{WaitKind, WaitReason};
use crate::config::overload::Load;
use crate::outside_memory::Origin;

mod curve;
mod estimator;
mod machine;
pub mod network;
mod reaction;
pub mod recording;
pub mod report;
mod seeds;

pub use curve::RunCurve;
pub use reaction::{Follows, Policy, Reaction};
pub use report::{
    CommandForecasts, Fidelity, Grouped, KeyStops, Lost, Overruns, Pair, Passed, ProtectionStops,
    Ratios, Report, Room, Scorecard, Series, Shares, Stats, Usage, Waits,
};

/// Within the stagger, so a pass sees each start the stagger lets through.
const STEP: Duration = Duration::from_secs(5);

pub const HORIZON: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Clone)]
pub struct Recording {
    pub memory: Memory,
    pub cpu: Cpu,
    pub load: Load,
    pub arrivals: Vec<Arrival>,
    pub history: HashMap<RepositoryId, RunHistory>,
    pub outside: Outside,
    pub policy: Policy,
    pub reaction: Reaction,
}

impl Recording {
    pub fn ramp_growth(&mut self) {
        for arrival in &mut self.arrivals {
            arrival.curve = arrival.curve.as_ref().map(|curve| curve.ramped(STEP));
        }
    }

    /// Begin at `start`: work that was queued before it arrives then, in the
    /// order it was queued, so work that waited for days doesn't have the
    /// replay cover those days too.
    pub fn begin_at(&mut self, start: UnixTime) {
        self.arrivals.sort_by_key(|arrival| arrival.at);
        for arrival in &mut self.arrivals {
            arrival.at = arrival.at.max(start);
        }
    }

    /// Returns how many. Protection stops a run that alone holds more than the
    /// machine's critical memory each time it starts, so its repeats would
    /// drown what a policy does with the rest.
    pub fn leave_out_larger(&mut self) -> usize {
        let before = self.arrivals.len();
        let critical = self.memory.critical;
        (self.arrivals).retain(|arrival| !arrival.is_run() || arrival.peak <= critical);
        before - self.arrivals.len()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    /// While none runs and memory outside Shoal's work has not grown.
    pub work: u64,
    pub critical: u64,
    /// `None` where the replay leaves them out: pauses then swap without limit,
    /// swap holds no margins, and the OOM killer kills nothing.
    pub swap: Option<Swap>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swap {
    pub ram: u64,
    /// Paused commands and running work past `ram` fill it, and past it the OOM
    /// killer kills the run that holds the most.
    pub disk: u64,
    /// In percent. What runs hold beyond it leaves RAM first and costs no pace.
    pub used_percent: u8,
    pub judges_overlap: bool,
}

impl Swap {
    fn used_of(self, held: u64) -> u64 {
        let used = u128::from(held) * u128::from(self.used_percent) / 100;
        u64::try_from(used).unwrap_or(u64::MAX)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cpu {
    pub cores: u32,
    /// No record keeps an agent's CPU.
    pub agent_millicores: u32,
}

impl Cpu {
    /// A coding agent's own process, whose builds and tests run as commands of
    /// their own.
    pub const DEFAULT_AGENT_CORES: f64 = 0.25;

    pub fn new(cores: u32, agent_cores: f64) -> Option<Self> {
        let valid = cores > 0 && (0.0..=f64::from(cores)).contains(&agent_cores);
        valid.then(|| Self {
            cores,
            agent_millicores: (agent_cores * 1000.0).round() as u32,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outside {
    pub before: Vec<Origin>,
    /// Past where [`Memory`] counts it, the earliest first; nothing before the
    /// first.
    pub growth: Vec<(UnixTime, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Estimates {
    Recorded,
    Calibrated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival {
    pub id: QueueEntryId,
    pub kind: WaitKind,
    pub repository: Option<RepositoryId>,
    pub space: Option<SpaceId>,
    pub priority: Priority,
    pub tier: Tier,
    pub at: UnixTime,
    pub light: bool,
    pub run: Option<RunOf>,
    pub estimate: Option<u64>,
    pub peak: u64,
    pub curve: Option<RunCurve>,
    pub runs_for: Option<Duration>,
    pub started_at: UnixTime,
    pub pooled: bool,
    pub follows: Option<Follows>,
    pub needs: Vec<Demand>,
    pub exclusive: Vec<Need<String>>,
}

impl Arrival {
    fn without_curve(&self) -> bool {
        self.is_run() && self.curve.as_ref().and_then(RunCurve::mean_cpu).is_none()
    }

    fn is_run(&self) -> bool {
        matches!(
            self.kind,
            WaitKind::Job | WaitKind::Command | WaitKind::SeedBuild
        )
    }

    fn agent(&self) -> bool {
        matches!(
            self.kind,
            WaitKind::Launch | WaitKind::Restore | WaitKind::Review
        )
    }

    fn memory_at(&self, reached: Option<Duration>) -> u64 {
        let curve = self.curve.as_ref();
        let held = curve
            .zip(reached)
            .and_then(|(curve, reached)| curve.memory_at(reached));
        held.unwrap_or(self.peak)
    }

    /// A run whose curve read no CPU demands nothing the store knows of.
    fn millicores_at(&self, reached: Option<Duration>, agent_millicores: u64) -> u64 {
        if self.agent() {
            return agent_millicores;
        }
        let curve = self.curve.as_ref();
        let cpu = curve
            .zip(reached)
            .and_then(|(curve, reached)| curve.cpu_at(reached));
        cpu.map_or(0, u64::from)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOf {
    pub repository: RepositoryId,
    pub key: RunKey,
    pub arguments: Option<bool>,
}

impl RunOf {
    fn asked(&self) -> Asked<'_> {
        Asked {
            key: &self.key,
            arguments: self.arguments,
        }
    }
}

pub fn replay(recording: &Recording, horizon: Duration, estimates: Estimates) -> Report {
    let mut arrivals = recording.arrivals.clone();
    arrivals.sort_by_key(|arrival| arrival.at);
    let Some(first) = arrivals.first().map(|arrival| arrival.at) else {
        return Report::default();
    };
    let last = arrivals.last().map_or(first, |arrival| arrival.at);
    let estimator = estimator::Estimator::new(estimates, recording.history.clone());
    let memory = (recording.memory, recording.outside.clone());
    let mut machine = machine::Machine::new(
        memory,
        (recording.cpu, recording.load),
        arrivals,
        estimator,
        first,
    )
    .under(recording.policy, recording.reaction);
    while !machine.settled() && machine.now <= last + horizon {
        machine.step(&Ranking, STEP);
    }
    machine.report()
}

fn band(rank: Option<&shoal_protocol::rank::QueueRank>) -> Band {
    rank.map_or(Band::Unranked, |rank| rank.band())
}

fn reason(held: Option<&crate::model::HeldBy>) -> WaitReason {
    held.map_or(WaitReason::Other, WaitReason::of)
}

type Ranks = HashMap<QueueEntryId, shoal_protocol::rank::QueueRank>;

fn ranked(
    scheduler: &dyn Scheduler,
    snapshot: &shoal_schedule::snapshot::Snapshot,
) -> (Vec<QueueEntryId>, Ranks) {
    let ranked = scheduler.rank(snapshot);
    let order = ranked.iter().map(|ranked| ranked.id.clone()).collect();
    let ranks = (ranked.into_iter())
        .map(|ranked| (ranked.id, ranked.rank))
        .collect();
    (order, ranks)
}

#[cfg(test)]
mod tests;
