//! A replay of recorded work through the queue's ranking and admission, over
//! a simulated clock and a machine whose memory and cores the work's
//! recorded curves fill step by step, which measures a policy against the
//! work a machine ran.
//! `docs/design/queue.md` says what it models.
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

/// How far the simulated clock moves between admission passes: within the
/// stagger, so a pass sees each start the stagger lets through.
const STEP: Duration = Duration::from_secs(5);

/// How long after the last arrival a replay of a machine's store ends,
/// whatever still waits or runs.
pub const HORIZON: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The work a machine ran, and the memory it ran in.
#[derive(Debug, Clone)]
pub struct Recording {
    pub memory: Memory,
    pub cpu: Cpu,
    /// The `load` the machine runs under, which sets how its work may use
    /// swap and its overload levels.
    pub load: Load,
    pub arrivals: Vec<Arrival>,
    /// What the runs that ended before the first arrival tell each
    /// repository's estimates.
    pub history: HashMap<RepositoryId, RunHistory>,
    pub outside: Outside,
    pub policy: Policy,
    pub reaction: Reaction,
}

impl Recording {
    /// Have each run's memory rise evenly over each step of its curve, rather
    /// than jump at the step's start to the most it held in it.
    pub fn ramp_growth(&mut self) {
        for arrival in &mut self.arrivals {
            arrival.curve = arrival.curve.as_ref().map(|curve| curve.ramped(STEP));
        }
    }

    /// Leave out the runs that alone hold more than the machine's critical
    /// memory, and return how many. Protection stops such a run each time it
    /// starts, so its repeats would drown what a policy does with the rest.
    pub fn leave_out_larger(&mut self) -> usize {
        let before = self.arrivals.len();
        let critical = self.memory.critical;
        (self.arrivals).retain(|arrival| !arrival.is_run() || arrival.peak <= critical);
        before - self.arrivals.len()
    }
}

/// The memory of the simulated machine, which the store does not record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    /// The bytes below the warning threshold that work may use while none
    /// runs and memory outside Shoal's work has not grown.
    pub work: u64,
    /// The bytes of running work and growth outside it past which memory
    /// is critical, and protection stops work.
    pub critical: u64,
    /// The RAM and swap on disk the kernel has, none where the replay
    /// leaves them out: pauses then swap without limit, swap holds no
    /// margins, and the OOM killer kills nothing.
    pub swap: Option<Swap>,
}

/// What the kernel holds running work in once it fills RAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swap {
    /// The bytes of running work and growth outside it that RAM holds,
    /// past which the kernel swaps.
    pub ram: u64,
    /// The bytes of swap on disk. Paused commands and running work past
    /// `ram` fill it, and past it the OOM killer kills the run that holds
    /// the most.
    pub disk: u64,
    /// The share, in percent, of what runs hold that they keep using. The
    /// rest leaves RAM first and costs no pace, and what they use past `ram`
    /// comes back as often as it leaves.
    pub used_percent: u8,
    /// Whether the daemon judges if sharing memory through swap helps.
    pub judges_overlap: bool,
}

impl Swap {
    /// What of `held` bytes the runs keep using.
    fn used_of(self, held: u64) -> u64 {
        let used = u128::from(held) * u128::from(self.used_percent) / 100;
        u64::try_from(used).unwrap_or(u64::MAX)
    }
}

/// The CPU of the simulated machine, which the store does not record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cpu {
    pub cores: u32,
    /// The thousandths of a core each running agent loads it with, since
    /// no record keeps an agent's CPU.
    pub agent_millicores: u32,
}

impl Cpu {
    /// The cores a running agent loads the CPU with unless the replay is
    /// told otherwise: a coding agent's own process, whose builds and tests
    /// run as commands of their own.
    pub const DEFAULT_AGENT_CORES: f64 = 0.25;

    /// The CPU of `cores`, each running agent loading `agent_cores` of
    /// them; none without a core, or where `agent_cores` lies outside
    /// none to all of them.
    pub fn new(cores: u32, agent_cores: f64) -> Option<Self> {
        let valid = cores > 0 && (0.0..=f64::from(cores)).contains(&agent_cores);
        valid.then(|| Self {
            cores,
            agent_millicores: (agent_cores * 1000.0).round() as u32,
        })
    }
}

/// What memory outside Shoal's work did on the machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outside {
    /// The origins that ended before the first arrival, which its margin
    /// starts from.
    pub before: Vec<Origin>,
    /// How far it grew past where [`Memory`] counts it, from each time on,
    /// the earliest first; nothing before the first.
    pub growth: Vec<(UnixTime, u64)>,
}

/// Which estimates a replay counts CI jobs, commands and seed builds at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Estimates {
    /// Those the queue recorded, which a stop leaves as they were.
    Recorded,
    /// Those the daemon computes from the runs before each arrival, the
    /// replay's own runs and stops included.
    Calibrated,
}

/// Work that joined the queue, with what it used once it ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival {
    pub id: QueueEntryId,
    pub kind: WaitKind,
    pub repository: Option<RepositoryId>,
    pub space: Option<SpaceId>,
    pub priority: Priority,
    /// The tier it had before it took rank from other work.
    pub tier: Tier,
    pub at: UnixTime,
    pub light: bool,
    /// The runs whose estimate counts a CI job, command or seed build.
    pub run: Option<RunOf>,
    /// The bytes admission counted it at, none where it counted none.
    pub estimate: Option<u64>,
    /// The most bytes it holds once it runs: all along for an agent and a
    /// run without a curve's memory.
    pub peak: u64,
    /// The memory and CPU a CI job, command or seed build used over its
    /// recorded run, none for an agent and for a run whose curve read
    /// nothing.
    pub curve: Option<RunCurve>,
    /// How long it runs once it starts; none until the replay ends, as for
    /// an agent whose end the store does not hold.
    pub runs_for: Option<Duration>,
    /// When it started on the machine that recorded it.
    pub started_at: UnixTime,
    /// Whether that machine claimed it from the hub's pool.
    pub pooled: bool,
    /// The work of its space whose start or end brought it on, none where it
    /// arrives when it did.
    pub follows: Option<Follows>,
    /// The caches it needs, none in a recording, which keeps none.
    pub needs: Vec<Demand>,
    /// The exclusive caches it claims as it starts, none in a recording.
    pub exclusive: Vec<Need<String>>,
}

impl Arrival {
    /// Whether it is a CI job, command or seed build whose curve read no
    /// CPU, which runs for its recorded duration.
    fn without_curve(&self) -> bool {
        self.is_run() && self.curve.as_ref().and_then(RunCurve::mean_cpu).is_none()
    }

    /// Whether it is a CI job, command or seed build, whose memory its
    /// curve gives.
    fn is_run(&self) -> bool {
        matches!(
            self.kind,
            WaitKind::Job | WaitKind::Command | WaitKind::SeedBuild
        )
    }

    /// Whether it starts an agent, which holds memory as long as it runs.
    fn agent(&self) -> bool {
        matches!(
            self.kind,
            WaitKind::Launch | WaitKind::Restore | WaitKind::Review
        )
    }

    /// The bytes it holds `reached` into its recorded run: what its curve
    /// recorded there, else its peak.
    fn memory_at(&self, reached: Option<Duration>) -> u64 {
        let curve = self.curve.as_ref();
        let held = curve
            .zip(reached)
            .and_then(|(curve, reached)| curve.memory_at(reached));
        held.unwrap_or(self.peak)
    }

    /// The millicores it demands `reached` into its recorded run: an
    /// agent `agent_millicores`, a run what its curve recorded there, and
    /// a run whose curve read no CPU nothing the store knows of.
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

/// The key of a repository's runs, which one estimate reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOf {
    pub repository: RepositoryId,
    pub key: RunKey,
    /// Whether arguments followed its configured command, as
    /// [`RunUsage::arguments`](shoal_daemon_base::run_usage::RunUsage) keeps
    /// it.
    pub arguments: Option<bool>,
}

impl RunOf {
    /// What a forecast of the run is asked for.
    fn asked(&self) -> Asked<'_> {
        Asked {
            key: &self.key,
            arguments: self.arguments,
        }
    }
}

/// Replay `recording` with the queue ordered as the daemon orders it and
/// work counted at `estimates`, until nothing is left to happen or
/// `horizon` after the last arrival.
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

/// The band `arrival`'s rank puts it in, as the queue's rank does.
fn band(rank: Option<&shoal_protocol::rank::QueueRank>) -> Band {
    rank.map_or(Band::Unranked, |rank| rank.band())
}

/// The reason `held` names, or else that no reason held it.
fn reason(held: Option<&crate::model::HeldBy>) -> WaitReason {
    held.map_or(WaitReason::Other, WaitReason::of)
}

/// The ranking of the waiting work, by entry.
type Ranks = HashMap<QueueEntryId, shoal_protocol::rank::QueueRank>;

/// Rank `snapshot` with `scheduler`, returning the entries first to start
/// first with each one's rank.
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
