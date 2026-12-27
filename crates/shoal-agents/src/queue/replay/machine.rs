//! The simulated machine a replay runs: the work that waits and runs, and
//! one admission pass per step through the daemon's own ranking and
//! admission, after which the running work shares the cores for the step.
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::Duration;

use shoal_curves::{FifoUse, Profile, Programs, Reading};
use shoal_daemon_base::run_usage::RunKey;
use shoal_ids::{
    execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::time::UnixTime;
use shoal_schedule::{
    feedback::Before,
    scheduler::Scheduler,
    snapshot::{self, Snapshot, Space, Steps},
    stopping::{self, Running, RunningAgent, RunningJob, RunningRun, StopOrder},
    warmth::AwaitedWarming,
};

use super::estimator::{Ended, Estimator};
use super::report::{Left, Shares, Tallies};
use super::{
    Arrival, Cpu, Follows, Memory, Outside, Policy, Reaction, Report, RunCurve, band, ranked,
    reason,
};
use crate::capacity::{self, Activity, Footprint, HostSample, JobCost, MachineCap, MemoryState};
use crate::config::{self, overload::Load};
use crate::queue::givers::SHOWS_SIZE;
use crate::queue::limits::{self, Admission, JobLimits, Limits, Waiting, Wake};
use crate::queue::state::PredictedRun;
use crate::queue::target::{CommandHold, Giver, Giving, give_back};
use crate::queue::timeline::{self, Timeline};
use crate::queue::waits::{WaitKind, WaitReason};
use shoal_protocol::runs::Estimate;

use command_outlook::CommandOutlook;
use feedback::Learned;
use followed::Followed;
use pool::Claim;
pub(super) use pool::{Bidding, PooledEvent};
use reacting::{Leaving, TokensDue};

mod claims;
mod command_outlook;
mod cpu;
mod feedback;
mod followed;
mod outside;
mod overlap;
mod overrun;
mod pool;
mod protection;
mod reacting;
mod swap;
#[cfg(test)]
mod tests;

/// Where a piece of work stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// It waits since `since`, to take up where it stopped where it
    /// `resumes`.
    Waiting {
        since: UnixTime,
        resumes: Option<Resume>,
    },
    /// It runs since `since`, with `left` of its recorded run to go; none
    /// where it runs until the replay ends.
    Running {
        since: UnixTime,
        left: Option<Duration>,
    },
    /// It ran whole from `since` until `ended`.
    Done { since: UnixTime, ended: UnixTime },
    /// The policy failed it as larger than the machine.
    TooLarge,
}

/// Where work that stopped part way takes up again once it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resume {
    /// A paused command, with the time it has left.
    Paused(Duration),
    /// An agent protection stopped, which the daemon restores once readings
    /// recover, with the time it has left; none where it runs until the
    /// replay ends.
    Restored(Option<Duration>),
}

impl State {
    /// Waiting since `since` to run from the start.
    fn queued(since: UnixTime) -> Self {
        Self::Waiting {
            since,
            resumes: None,
        }
    }
}

/// A piece of recorded work and where it stands.
#[derive(Debug, Clone)]
struct Work {
    arrival: Arrival,
    state: State,
    /// Whether it has started, which a later pause or stop leaves as it is.
    started: bool,
    /// How long it has run since it last started from its beginning, its
    /// pauses left out.
    ran: Duration,
    /// What admission counted it at, none while its estimate is unknown,
    /// as it last joined the queue.
    estimate: Option<Estimate>,
    /// What the replay read of it from its start until it stops or ends;
    /// none for an agent and for a run without a curve.
    followed: Option<Followed>,
    /// What was expected of it as it last started from its beginning, for a
    /// configured command.
    outlook: Option<CommandOutlook>,
    /// The bytes an idle machine let it use as its margin gave way, none
    /// where its whole estimate fit.
    may_use: Option<u64>,
    /// The exclusive caches it holds from its start until it stops or ends,
    /// none of those it has a temporary directory for.
    claimed: Vec<String>,
    /// Whether protection stopped it since it last ran, so it waits for
    /// healthy readings.
    after_stop: bool,
    /// Where it stands in the hub's pool, for a pooled start or CI job
    /// this machine has yet to start.
    claim: Option<Claim>,
    /// Whether it came from the hub's pool, whose replay counts its wait.
    pooled: bool,
    /// The bytes of it in swap since a pause.
    swapped: u64,
    /// The bytes of its pause that have yet to move to swap.
    to_swap: u64,
    /// The pause or stop decided for it, which has yet to take effect.
    leaving: Option<Leaving>,
    /// Whether the estimates passed the machine's memory as it last started.
    foreseen: bool,
    /// How its last start ended.
    before: Before,
    /// What it held as its tokens were withheld, which leaves it one job.
    withheld: Option<u64>,
    tokens_due: Option<TokensDue>,
    /// How long it has gone without using the CPU.
    idle_for: Duration,
}

impl Work {
    fn agent(&self) -> bool {
        self.arrival.agent()
    }

    /// Whether it is a command or seed build, which admission measures.
    fn measured(&self) -> bool {
        matches!(self.arrival.kind, WaitKind::Command | WaitKind::SeedBuild)
    }

    /// The workspace a CI job runs in, which the stop order names it by:
    /// one of its own, named after its entry.
    fn job_space(&self) -> SpaceId {
        format!("job {}", self.arrival.id).into()
    }

    /// The execution an agent runs as, which the stop order names it by.
    fn execution(&self) -> ExecutionId {
        self.arrival.id.to_string().into()
    }

    fn waiting(&self) -> bool {
        matches!(self.state, State::Waiting { .. })
    }

    /// Whether it waits for admission to start it, or for this machine to
    /// bid for it: waiting work, but no task whose claim bids already.
    fn admissible(&self) -> bool {
        self.waiting() && !matches!(self.claim, Some(Claim::Bidding { .. }))
    }

    /// Whether its claim holds an agent's slot: a pooled start's, from its
    /// bid until it starts.
    fn claims_slot(&self) -> bool {
        self.claim.is_some_and(Claim::holds_room) && self.arrival.kind != WaitKind::Job
    }

    /// Whether its claim holds a CI job's room, from its bid until it
    /// starts.
    fn claims_job(&self) -> bool {
        self.claim.is_some_and(Claim::holds_room) && self.arrival.kind == WaitKind::Job
    }

    /// Whether it waits to take up where it stopped.
    fn resuming(&self) -> bool {
        matches!(
            self.state,
            State::Waiting {
                resumes: Some(_),
                ..
            }
        )
    }

    /// How long admission predicts it takes from its start, as its
    /// estimate says, none while that is unknown.
    fn predicted(&self) -> Option<Duration> {
        self.estimate.and_then(|estimate| estimate.runs_for())
    }

    /// How long admission predicts it takes, or for a paused command what
    /// it has left of that, none once it ran past that.
    fn runs_for(&self) -> Option<Duration> {
        match self.state {
            State::Waiting {
                resumes: Some(Resume::Paused(_)),
                ..
            } => timeline::remaining(self.predicted(), self.ran),
            _ => self.predicted(),
        }
    }

    /// What admission counts it at now: its estimate, or once it runs
    /// what its forecast predicts it needs, as the daemon counts a running
    /// command, seed build or CI job.
    fn counted(&self) -> Option<Estimate> {
        let prediction = (self.followed.as_ref()).and_then(Followed::prediction);
        let estimated = JobCost {
            estimate: self.estimate,
            ..JobCost::default()
        };
        estimated.predicted(prediction).estimate
    }

    /// The bytes admission counts it at, none while its estimate is
    /// unknown.
    fn expected(&self) -> Option<u64> {
        self.counted().map(|estimate| estimate.memory)
    }

    /// The bytes it was admitted at, as its run's record counts them: its
    /// estimate, or the less an idle machine let it use.
    fn admitted_at(&self) -> Option<u64> {
        let estimate = self.estimate.map(|estimate| estimate.memory);
        estimate.map(|estimate| self.may_use.map_or(estimate, |may| estimate.min(may)))
    }

    /// A job's cost: what admission counts it at.
    fn job_cost(&self) -> JobCost {
        JobCost {
            estimate: self.counted(),
            ..JobCost::default()
        }
    }

    /// When the build ends, as the timeline predicts it from its estimate
    /// and how long it ran, with its estimate counted at no more than
    /// `cap`, none for other work and for a build that does not run.
    fn running_build(&self, cap: MachineCap) -> Option<timeline::Running> {
        let State::Running { .. } = self.state else {
            return None;
        };
        let build = self.measured() || self.arrival.kind == WaitKind::Job;
        let estimate = self.counted().map(|estimate| cap.estimate(estimate));
        let expected = estimate.map_or(0, |estimate| estimate.memory);
        let margin =
            (estimate.and_then(|estimate| estimate.margin)).map_or(0, |margin| margin.memory);
        let holds = self.holds();
        let margin = capacity::unused_margin(expected, margin, holds);
        build.then(|| {
            timeline::Running::of((expected.max(holds), margin), self.ran, self.predicted())
        })
    }

    /// What its predicted rest leaves beyond what admission counts it at
    /// under `cap`, in each step from now, while it is a command or seed
    /// build that runs. Its rest takes its whole margin, as the daemon
    /// predicts it, and only its count takes the cap.
    fn relief(&self, cap: MachineCap) -> Option<Profile> {
        if !self.measured() || !matches!(self.state, State::Running { .. }) {
            return None;
        }
        let estimate = self.counted()?;
        let margin = |estimate: Estimate| estimate.margin.map_or(0, |margin| margin.memory);
        let rest = (self.followed.as_ref()).and_then(|followed| followed.rest(margin(estimate)));
        let capped = cap.estimate(estimate);
        let run = PredictedRun {
            counted: capped.memory.max(self.holds()),
            using: self.holds(),
            kept: margin(capped),
            rest: rest.as_ref(),
        };
        Some(run.relief())
    }

    /// The millicores it demands at its point in its run, while it runs:
    /// an agent `agent_millicores`, and a run what its curve recorded there.
    /// A run without a curve loads nothing the store knows of.
    fn demand(&self, agent_millicores: u64) -> u64 {
        match self.state {
            State::Running { .. } => {
                let demand = self.arrival.millicores_at(self.reached(), agent_millicores);
                demand / u64::from(self.withheld_jobs())
            }
            State::Waiting { .. } | State::Done { .. } | State::TooLarge => 0,
        }
    }

    /// How far into its recorded run a run has come, while it runs or a
    /// pause holds it; none for an agent and for work that runs until the
    /// replay ends.
    fn reached(&self) -> Option<Duration> {
        let left = match self.state {
            State::Running { left, .. } => left?,
            State::Waiting {
                resumes: Some(Resume::Paused(left)),
                ..
            } => left,
            State::Waiting { .. } | State::Done { .. } | State::TooLarge => return None,
        };
        Some(self.arrival.runs_for?.saturating_sub(left))
    }

    /// The bytes it holds now: what its curve recorded where it has come
    /// to, else its peak.
    fn holds(&self) -> u64 {
        let holds = self.arrival.memory_at(self.reached());
        match self.withheld_jobs() {
            1 => holds,
            jobs => {
                let floor = self.least_held().min(holds);
                floor + (holds - floor) / u64::from(jobs)
            }
        }
    }

    /// The bytes of it in RAM.
    fn resident(&self) -> u64 {
        self.holds().saturating_sub(self.swapped)
    }

    /// The most bytes it held so far: the most its curve recorded up to
    /// where it has come to, else its peak.
    fn most_held(&self) -> u64 {
        let curve = self.arrival.curve.as_ref();
        let most = curve
            .zip(self.reached())
            .and_then(|(curve, reached)| curve.most_until(reached));
        most.unwrap_or(self.arrival.peak)
    }

    /// The bytes it holds beyond what admission counted it at, while it
    /// is a CI job, command or seed build that runs.
    fn overrun(&self) -> Option<u64> {
        if !self.arrival.is_run() || !matches!(self.state, State::Running { .. }) {
            return None;
        }
        let counted = self.expected()?;
        let counted = self.may_use.map_or(counted, |may| counted.min(may));
        Some(self.holds().saturating_sub(counted)).filter(|over| *over > 0)
    }

    /// The millicores it needs to run at its recorded pace: an agent's
    /// `agent_millicores`, a run's mean, or a core for a run without a
    /// curve.
    fn cpu_need(&self, agent_millicores: u64) -> u64 {
        let mean = self.arrival.curve.as_ref().and_then(RunCurve::mean_cpu);
        match (mean, self.agent()) {
            (_, true) => agent_millicores,
            (Some(mean), false) => u64::from(mean),
            (None, false) => 1000,
        }
    }

    /// Whether the CPU's share and swap slow it: a run with a curve. An
    /// agent's end comes from its recorded stop, and a run without a curve
    /// takes its recorded duration.
    fn slows(&self) -> bool {
        let cpu = self.arrival.curve.as_ref().and_then(RunCurve::mean_cpu);
        !self.agent() && cpu.is_some()
    }

    /// Have its forecast follow what it holds and uses where it has come
    /// to, while it runs, read at how long it has run.
    fn report_reading(&mut self) {
        if !matches!(self.state, State::Running { .. }) {
            return;
        }
        let (Some(reached), held) = (self.reached(), self.holds()) else {
            return;
        };
        let cpu = (self.arrival.curve.as_ref()).and_then(|curve| curve.cpu_at(reached));
        let ran = self.ran;
        let Some(followed) = self.followed.as_mut() else {
            return;
        };
        followed.record(Reading {
            at: ran,
            memory: held,
            cpu: cpu.map(|millicores| shoal_curves::Cpu::Cores(f64::from(millicores) / 1000.0)),
            concurrency: None,
            programs: Programs::new(),
            fifo: FifoUse::Unknown,
        });
    }

    /// How it ended once it ran whole, as its key's runs keep it.
    fn ended_whole(&mut self) -> Ended {
        let run = (self.followed.take()).map(|followed| followed.end(self.ran));
        let (curve, shortfall) =
            run.map_or_else(Default::default, |run| (run.curve, run.shortfall));
        Ended::Whole { curve, shortfall }
    }

    /// Run it through `step` at `share` of its recorded pace, once its
    /// pages are back from swap.
    fn progress(&mut self, step: Duration, share: f64) {
        if self.swapped > 0 {
            return;
        }
        let share = share / f64::from(self.withheld_jobs());
        let State::Running { since, left } = self.state else {
            return;
        };
        let Some(left) = left else {
            self.ran += step;
            return;
        };
        let slowed = share < 1.0;
        let done = match slowed {
            true => step.mul_f64(share),
            false => step,
        }
        .min(left);
        let took = match slowed {
            true => done.div_f64(share),
            false => done,
        };
        self.ran += took.min(step);
        self.state = State::Running {
            since,
            left: Some(left - done),
        };
    }

    /// How many times its recorded duration it took to run, its waits and
    /// pauses left out.
    fn slowdown(&self) -> Option<f64> {
        let recorded = self
            .arrival
            .runs_for
            .filter(|runs_for| !runs_for.is_zero())?;
        Some(self.ran.as_secs_f64() / recorded.as_secs_f64())
    }

    /// How long it has run at `now`, while it runs.
    fn running_for(&self, now: UnixTime) -> Option<Duration> {
        match self.state {
            State::Running { since, .. } => Some(now.duration_since(since)),
            _ => None,
        }
    }

    /// What it does to measured memory at `now`, as the daemon counts its
    /// slot or its run; none for a light agent, which holds no slot.
    fn activity(&self, now: UnixTime) -> Option<Activity> {
        if let Some(claim) = self.claim {
            return self.claimed(claim);
        }
        let age = self.running_for(now)?;
        let arrival = &self.arrival;
        Some(match arrival.kind {
            _ if arrival.light => return None,
            WaitKind::Launch | WaitKind::Restore => Activity::Running {
                age,
                memory: Some(arrival.peak),
            },
            WaitKind::Review => Activity::Running { age, memory: None },
            WaitKind::Job => Activity::Job {
                age,
                cost: self.job_cost(),
                memory: Some(self.holds()),
                outlasting: Some(0),
            },
            WaitKind::Command | WaitKind::SeedBuild => Activity::Measured {
                expected: self.expected(),
                margin: (self.counted().and_then(|estimate| estimate.margin))
                    .map_or(0, |margin| margin.memory),
                using: self.holds(),
            },
        })
    }

    /// What its `claim` holds of measured memory, as the daemon counts a
    /// pooled claim: a start's slot, or a job that just started while it
    /// bids, whose memory is the target set's to make room for once won. An
    /// offer holds nothing.
    fn claimed(&self, claim: Claim) -> Option<Activity> {
        let job = self.arrival.kind == WaitKind::Job;
        Some(match (claim, job) {
            (Claim::Offered { .. }, _) => return None,
            (Claim::Bidding { .. }, true) => Activity::Job {
                age: Duration::ZERO,
                cost: self.job_cost(),
                memory: None,
                outlasting: None,
            },
            (Claim::Won, true) => Activity::GrantedJob,
            (Claim::Bidding { .. } | Claim::Won, false) => Activity::Pooled,
        })
    }

    /// What admission weighs it as while it waits.
    fn weighed(&self) -> limits::Work {
        match (self.claim, self.arrival.kind) {
            (Some(Claim::Offered { .. }), WaitKind::Job) => {
                return limits::Work::PooledJob {
                    cost: self.job_cost(),
                };
            }
            (Some(Claim::Offered { .. }), _) => return limits::Work::Pooled,
            (Some(Claim::Won), WaitKind::Launch) => return limits::Work::Launch { at_once: true },
            _ => {}
        }
        let after_stop = self.after_stop;
        match self.arrival.kind {
            WaitKind::Launch | WaitKind::Restore if after_stop => limits::Work::Restore {
                holds_slot: false,
                wake: Wake::Recovery { keeps_slot: false },
            },
            WaitKind::Launch => limits::Work::Launch { at_once: false },
            WaitKind::Restore => limits::Work::Restore {
                holds_slot: false,
                wake: Wake::Slot,
            },
            WaitKind::Job => limits::Work::Job {
                cost: self.job_cost(),
            },
            WaitKind::Review => limits::Work::OneShot { after_stop },
            WaitKind::Command | WaitKind::SeedBuild => limits::Work::Measured {
                expected: self.expected(),
                footprint: self.footprint(),
                runs_for: self.runs_for(),
                after_stop,
            },
        }
    }

    /// All a command or seed build uses once it runs: its estimate, and a
    /// paused one at least what it held as it paused.
    fn footprint(&self) -> Option<Footprint> {
        let estimated = self.counted().as_ref().map(Footprint::of);
        match self.paused() {
            true => Some(estimated.unwrap_or_default().at_least(self.holds())),
            false => estimated,
        }
    }

    /// Whether a pause holds it, its memory in swap.
    fn paused(&self) -> bool {
        matches!(
            self.state,
            State::Waiting {
                resumes: Some(Resume::Paused(_)),
                ..
            }
        )
    }

    /// What it is as the ranking reads it.
    fn ranked_work(&self) -> snapshot::Work {
        let space = self.arrival.space.clone();
        match (self.arrival.kind, space) {
            (WaitKind::Restore, Some(space)) => snapshot::Work::Restore { space },
            (WaitKind::Launch | WaitKind::Restore, space) => snapshot::Work::Launch { space },
            (WaitKind::Job, space) => snapshot::Work::Job {
                tier: self.arrival.tier,
                spaces: space.into_iter().collect(),
                run: None,
                default_branch: false,
            },
            (WaitKind::Review | WaitKind::Command, space) => snapshot::Work::OneShot { space },
            (WaitKind::SeedBuild, _) => snapshot::Work::SeedBuild {
                cache: self.warmed().unwrap_or_default().to_owned(),
            },
        }
    }

    /// The cache a seed build warms, as its runs are kept.
    fn warmed(&self) -> Option<&str> {
        match &self.arrival.run.as_ref()?.key {
            RunKey::SeedBuild { cache } => Some(cache),
            RunKey::CiJob { .. } | RunKey::Command(_) => None,
        }
    }
}

/// The work of a replay and the memory it runs in, at one moment.
pub(super) struct Machine {
    pub(super) now: UnixTime,
    memory: Memory,
    cores: cpu::Cores,
    /// The daemon's settings under the machine's `load`.
    settings: config::machine::Machine,
    outside: outside::Followed,
    /// The work that has yet to arrive, the earliest first.
    ahead: VecDeque<Arrival>,
    /// The work that arrived, in the order it did.
    work: Vec<Work>,
    /// What the pooled tasks did since the replay last took it.
    pooled_events: Vec<(QueueEntryId, PooledEvent)>,
    /// The spaces of the work that has arrived, as its latest arrival
    /// describes each.
    spaces: HashMap<SpaceId, Space>,
    estimator: Estimator,
    tallies: Tallies,
    /// The overruns past memory's critical level.
    overruns: overrun::Watch,
    overlapping: overlap::Overlapping,
    reaction: Reaction,
    /// What `Policy::Feedback` learned; none under `Policy::Estimates`.
    learned: Option<Learned>,
    /// The work that arrives once the work it follows starts or ends.
    following: HashMap<QueueEntryId, Vec<(Duration, Arrival)>>,
}

/// What one admission pass decided.
struct Pass {
    admission: Admission,
}

impl Machine {
    pub(super) fn new(
        (memory, outside): (Memory, Outside),
        (cpu, load): (Cpu, Load),
        arrivals: Vec<Arrival>,
        estimator: Estimator,
        start: UnixTime,
    ) -> Self {
        Self {
            now: start,
            memory,
            cores: cpu::Cores::new(cpu),
            settings: config::machine::Machine::under(load),
            outside: outside::Followed::new(outside),
            ahead: arrivals.into(),
            work: Vec::new(),
            pooled_events: Vec::new(),
            spaces: HashMap::new(),
            estimator,
            tallies: Tallies::new(start),
            overruns: overrun::Watch::new(start),
            overlapping: overlap::Overlapping::default(),
            reaction: Reaction::default(),
            learned: None,
            following: HashMap::new(),
        }
        .holding_followers()
    }

    /// The machine under `policy`, answering as `reaction` says.
    pub(super) fn under(self, policy: Policy, reaction: Reaction) -> Self {
        Self {
            reaction,
            learned: (policy == Policy::Feedback).then(Learned::default),
            ..self
        }
    }

    /// Hold back the arrivals that follow other work of the replay.
    fn holding_followers(mut self) -> Self {
        let ahead = std::mem::take(&mut self.ahead);
        let known: std::collections::HashSet<QueueEntryId> =
            ahead.iter().map(|arrival| arrival.id.clone()).collect();
        for arrival in ahead {
            match arrival.follows.clone() {
                Some(Follows { work, gap }) if known.contains(&work) => {
                    let followers = self.following.entry(work).or_default();
                    followers.push((gap, arrival));
                }
                _ => self.ahead.push_back(arrival),
            }
        }
        self
    }

    /// Let the work that follows `id` arrive, `id` having started or ended
    /// at `at`.
    fn release_followers(&mut self, id: &QueueEntryId, at: UnixTime) {
        for (gap, arrival) in self.following.remove(id).unwrap_or_default() {
            let arrival = Arrival {
                at: at + gap,
                ..arrival
            };
            let place = self.ahead.partition_point(|ahead| ahead.at <= arrival.at);
            self.ahead.insert(place, arrival);
        }
    }

    /// Whether nothing is left to happen: all work arrived, none waits,
    /// what runs runs until the replay ends, and memory outside Shoal no
    /// longer changes beside it.
    pub(super) fn settled(&self) -> bool {
        self.ahead.is_empty()
            && (self.work.iter()).all(|work| match work.state {
                State::Waiting { .. } => false,
                State::Running { left, .. } => left.is_none(),
                State::Done { .. } | State::TooLarge => true,
            })
            && !self.outside_changes_beside_work()
    }

    /// Whether memory outside Shoal changes later while work runs, which
    /// protection may then stop.
    fn outside_changes_beside_work(&self) -> bool {
        let running = (self.work.iter()).any(|work| matches!(work.state, State::Running { .. }));
        running && self.outside.unread()
    }

    /// One admission pass, then `step` of simulated time.
    pub(super) fn step(&mut self, scheduler: &dyn Scheduler, step: Duration) {
        self.arrive();
        self.finish();
        self.outside.follow(self.now);
        self.take_effect();
        match self.learned.take() {
            Some(learned) => self.follow_feedback(scheduler, learned, step),
            None => {
                self.end_long_pauses();
                self.protect(scheduler);
                let pass = self.pass(scheduler);
                self.account(&pass, step);
                self.apply(pass);
            }
        }
        self.advance(step);
        self.kill_out_of_memory();
        self.now = self.now + step;
    }

    pub(super) fn report(self) -> Report {
        let unstarted = (self.work.iter())
            .filter(|work| !work.started && !work.pooled)
            .count()
            + self.ahead.len()
            + self.following.values().map(Vec::len).sum::<usize>();
        let unended = (self.work.iter())
            .filter(|work| work.started && work.arrival.is_run() && !work.pooled)
            .filter(|work| !matches!(work.state, State::Done { .. } | State::TooLarge))
            .count();
        let without_curve = (self.work.iter())
            .filter(|work| !work.pooled)
            .map(|work| &work.arrival)
            .chain(&self.ahead)
            .filter(|arrival| arrival.without_curve())
            .count();
        let left = Left {
            unstarted,
            unended,
            without_curve,
        };
        self.tallies.report(self.now, left)
    }

    /// Let the work whose time has come join the queue.
    fn arrive(&mut self) {
        while (self.ahead.front()).is_some_and(|arrival| arrival.at <= self.now) {
            let Some(arrival) = self.ahead.pop_front() else {
                break;
            };
            let since = arrival.at;
            self.queue(arrival, since, None);
        }
    }

    /// Queue `arrival`, waiting since `since`, with its `claim` of a
    /// pooled task.
    fn queue(&mut self, arrival: Arrival, since: UnixTime, claim: Option<Claim>) {
        if let (Some(space), false) = (&arrival.space, arrival.kind == WaitKind::Job) {
            let described = describe(&arrival);
            (self.spaces.entry(space.clone()))
                .and_modify(|known| {
                    known.priority = described.priority;
                    known.tier = described.tier;
                })
                .or_insert(described);
        }
        self.work.push(Work {
            estimate: self.estimator.estimate(&arrival),
            followed: None,
            outlook: None,
            may_use: None,
            claimed: Vec::new(),
            arrival,
            state: State::queued(since),
            started: false,
            ran: Duration::ZERO,
            after_stop: false,
            pooled: claim.is_some(),
            claim,
            swapped: 0,
            to_swap: 0,
            leaving: None,
            foreseen: false,
            before: Before::New,
            withheld: None,
            tokens_due: None,
            idle_for: Duration::ZERO,
        });
    }

    /// End the runs whose time has come, each a whole run of its key.
    fn finish(&mut self) {
        let mut ended_runs = Vec::new();
        for work in &mut self.work {
            if let State::Running {
                since,
                left: Some(left),
            } = work.state
                && left.is_zero()
            {
                work.state = State::Done {
                    since,
                    ended: self.now,
                };
                work.leaving = None;
                work.to_swap = 0;
                self.tallies.finished += usize::from(!work.pooled);
                if work.pooled {
                    let ended = PooledEvent::Ended(self.now);
                    self.pooled_events.push((work.arrival.id.clone(), ended));
                } else {
                    let slowdown = work.slows().then(|| work.slowdown()).flatten();
                    let span = (work.arrival.at, self.now);
                    self.tallies.ended(work.arrival.kind, span, slowdown);
                }
                let ran = (self.now, self.now.duration_since(since));
                let ended = work.ended_whole();
                if let (Some(outlook), Ended::Whole { curve, .. }) = (work.outlook.take(), &ended)
                    && let Some(passed) = outlook.passed(curve)
                {
                    (self.tallies.command_forecasts).count(outlook.arguments, passed);
                }
                (self.estimator).ended(&work.arrival, work.admitted_at(), ran, ended);
                ended_runs.push(work.arrival.id.clone());
            }
        }
        self.ends_showed(&ended_runs);
        for id in ended_runs {
            self.release_followers(&id, self.now);
        }
    }

    /// Stop each command paused for longer than the daemon lets a pause
    /// last; it runs again from its start once it fits.
    fn end_long_pauses(&mut self) {
        for work in &mut self.work {
            if work.paused_too_long(self.now) {
                self.tallies.lost(work.ran, work.foreseen);
                work.start_over(self.now);
                self.tallies.stops += 1;
            }
        }
    }

    /// Run the running work through `step`, each run with a curve at the
    /// share of its demand the cores give, and count what it used.
    fn advance(&mut self, step: Duration) {
        let demands = self.demands();
        let demand = demands.iter().sum();
        let resident = self.resident_share();
        let pace = self.cores.share(demand) * resident;
        self.count_usage(step, &demands, pace);
        self.count_overlap(step, &demands, pace);
        self.count_overruns(step);
        if let Some(swap) = self.memory.swap {
            self.tallies.past_ram(self.past_ram(swap), step);
        }
        self.move_pages(step);
        for work in &mut self.work {
            work.progress(step, if work.slows() { pace } else { 1.0 });
            work.report_reading();
            work.follow_idling(step);
        }
        let used = (demand as f64 * resident) as u64;
        self.cores
            .record((self.now, step), used, &self.settings.overload);
    }

    /// The millicores each piece of work demands of the cores.
    fn demands(&self) -> Vec<u64> {
        let agent = self.cores.agent_millicores();
        self.work.iter().map(|work| work.demand(agent)).collect()
    }

    /// Count what the running work used of the cores and memory over
    /// `step`: each piece `share` of its entry in `demands`, and the peak
    /// it holds.
    fn count_usage(&mut self, step: Duration, demands: &[u64], share: f64) {
        let capacity = self.cores.capacity();
        let shares = |millicores: u64, bytes: u64| Shares {
            cpu: millicores as f64 * share / capacity.max(1) as f64,
            memory: bytes as f64 / self.memory.work.max(1) as f64,
        };
        let mut by_kind: BTreeMap<WaitKind, (u64, u64)> = BTreeMap::new();
        for (work, demand) in self.work.iter().zip(demands) {
            if matches!(work.state, State::Running { .. }) {
                let used = by_kind.entry(work.arrival.kind).or_default();
                *used = (used.0 + demand, used.1 + work.holds());
            }
        }
        let demand = demands.iter().sum();
        let overall = shares(demand, self.in_use());
        let by_kind = (by_kind.into_iter())
            .map(|(kind, (demand, bytes))| (kind, shares(demand, bytes)))
            .collect();
        self.tallies.used(self.now, step, overall, by_kind);
    }

    /// Count each run that holds more than admission counted it at over
    /// `step`.
    fn count_overruns(&mut self, step: Duration) {
        for work in &self.work {
            if let Some(over) = work.overrun() {
                self.tallies.overran(&work.arrival.id, over, step);
            }
        }
    }

    /// One admission pass over the waiting work, ranked by `scheduler`.
    fn pass(&self, scheduler: &dyn Scheduler) -> Pass {
        self.pass_over(scheduler, |_| true)
    }

    /// One admission pass over the waiting work that `weighed` picks.
    fn pass_over(&self, scheduler: &dyn Scheduler, weighed: impl Fn(&Work) -> bool) -> Pass {
        let snapshot = self.snapshot();
        let (order, ranks) = ranked(scheduler, &snapshot);
        let by_id: HashMap<&QueueEntryId, &Work> = (self.work.iter())
            .filter(|work| work.admissible() && weighed(work))
            .filter(|work| self.awaited(&work.arrival).is_empty())
            .map(|work| (&work.arrival.id, work))
            .collect();
        let ready: Vec<&Work> = (order.iter())
            .filter_map(|id| by_id.get(id).copied())
            .collect();
        let waiting: Vec<Waiting> = (self.claimable(ready).into_iter())
            .map(|work| {
                let id = &work.arrival.id;
                Waiting {
                    id: id.clone(),
                    repository: None,
                    work: work.weighed(),
                    light: work.arrival.light,
                    band: band(ranks.get(id)),
                }
            })
            .collect();
        let limits = Limits {
            won: self.won(&ranks),
            ..self.limits(&scheduler.stop_order(&snapshot))
        };
        let recovered = self.in_use() <= self.memory.work;
        let admission = limits::admit(&self.slots(), &waiting, &limits, recovered);
        Pass { admission }
    }

    /// The heavy agents' slots taken: those of running heavy agents, and
    /// those pooled starts' claims hold.
    fn slots(&self) -> Vec<Option<RepositoryId>> {
        let running = (self.work.iter())
            .filter(|work| work.agent() && !work.arrival.light)
            .filter(|work| matches!(work.state, State::Running { .. }));
        let claimed = (self.work.iter()).filter(|work| work.claims_slot());
        vec![None; running.count() + claimed.count()]
    }

    /// What the ranking reads: the waiting work, the spaces and the running
    /// commands, which the stop order reads.
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            entries: self.entries(Work::admissible, |work| match work.state {
                State::Waiting { since, .. } => since,
                _ => work.arrival.at,
            }),
            spaces: self.spaces.clone(),
            running: self.running(),
            command_waits: self.cache_waits(),
            ..Snapshot::default()
        }
    }

    /// The work `ranked` picks that has not ended, as the ranking reads it,
    /// queued since `since`.
    fn entries(
        &self,
        ranked: impl Fn(&Work) -> bool,
        since: impl Fn(&Work) -> UnixTime,
    ) -> Vec<snapshot::Entry> {
        let live = |work: &&Work| !matches!(work.state, State::Done { .. } | State::TooLarge);
        (self.work.iter().enumerate())
            .filter(|(_, work)| live(work))
            .filter(|(_, work)| ranked(work))
            .map(|(arrival, work)| snapshot::Entry {
                id: work.arrival.id.clone(),
                name: work.arrival.id.to_string(),
                priority: Some(work.arrival.priority),
                work: work.ranked_work(),
                queued_at: since(work),
                arrival,
                repository: work.arrival.repository.clone(),
                areas: Vec::new(),
                scarcity: work.scarcity(),
                awaits: self.awaited(&work.arrival),
            })
            .collect()
    }

    /// The warmings, waiting or running, that `arrival` still awaits. The
    /// replay knows no commits, so each brings it useful outputs.
    fn awaited(&self, arrival: &Arrival) -> Vec<AwaitedWarming> {
        let warms = |work: &Work, cache: &str| {
            work.arrival.kind == WaitKind::SeedBuild
                && work.arrival.repository == arrival.repository
                && work.warmed() == Some(cache)
                && !matches!(work.state, State::Done { .. } | State::TooLarge)
        };
        let behind = self.warmings_ahead(arrival);
        (arrival.needs.iter())
            .filter(|need| self.work.iter().any(|work| warms(work, &need.cache)))
            .filter_map(|need| need.awaited(arrival.at, self.now))
            .filter(|awaited| !behind.iter().any(|holder| holder.cache == awaited.cache))
            .chain(behind.iter().cloned())
            .collect()
    }

    /// The running work the stop order reads: CI jobs, commands and seed
    /// builds, and agents of a space, all counted as working, since the
    /// store records no turns.
    fn running(&self) -> Running {
        let now = self.now;
        let runs = (self.work.iter())
            .filter(|work| work.measured())
            .filter_map(|work| {
                Some(RunningRun {
                    id: work.arrival.id.clone(),
                    space: (work.arrival.kind == WaitKind::Command)
                        .then(|| work.arrival.space.clone())
                        .flatten(),
                    running_for: work.running_for(now)?,
                    paused: false,
                })
            })
            .collect();
        let jobs = (self.work.iter())
            .filter(|work| work.arrival.kind == WaitKind::Job)
            .filter_map(|work| {
                let State::Running { since, .. } = work.state else {
                    return None;
                };
                Some(RunningJob {
                    space: work.job_space(),
                    started: since,
                })
            })
            .collect();
        let agents = (self.work.iter())
            .filter(|work| work.agent())
            .filter_map(|work| {
                Some(RunningAgent {
                    execution: work.execution(),
                    space: work.arrival.space.clone()?,
                    light: work.arrival.light,
                    running_for: work.running_for(now)?,
                    interacted_at: None,
                    idle_since: None,
                    memory_bytes: Some(work.arrival.peak),
                })
            })
            .collect();
        Running {
            jobs,
            runs,
            agents,
            ..Running::default()
        }
    }

    /// The limits of a dynamic machine whose reading is what the running
    /// work holds, with the commands that give memory back in `stops`'
    /// order.
    fn limits(&self, stops: &StopOrder) -> Limits {
        let cap = self.cap();
        let activities = self.activities();
        let sample = self.sample();
        let overload = &self.settings.overload;
        let counted = || capacity::Agents::count(activities.iter().copied());
        let room = capacity::agent_room(&sample, counted(), overload);
        let running = |kind: fn(&Work) -> bool| {
            (self.work.iter())
                .filter(|work| kind(work) && work.running_for(self.now).is_some())
                .count()
        };
        let claimed_jobs = self.work.iter().filter(|work| work.claims_job()).count();
        Limits {
            jobs: JobLimits {
                running: (running(|work| work.arrival.kind == WaitKind::Job) + claimed_jobs) as u32,
                cpu: Some(self.cores.reading(overload)),
                ..JobLimits::default()
            },
            givers: self.givers(stops),
            relief: (self.work.iter())
                .filter_map(|work| work.relief(cap))
                .fold(Profile::default(), |sum, relief| sum.plus(&relief)),
            cap,
            margin_pool: counted().margin_reserve,
            budget: capacity::budget(&sample, counted(), overload),
            allowance: self.planned_overrun(sample.lent.bytes),
            timeline: Timeline {
                now: self.now,
                running: (self.work.iter())
                    .filter_map(|work| work.running_build(cap))
                    .collect(),
                swap: self.reserve_swap(),
            },
            ..Limits::new(room, capacity::measured_room(&sample, counted(), overload))
        }
    }

    /// The work that runs or waits, as admission counts it under the
    /// machine's cap.
    fn activities(&self) -> Vec<Activity> {
        let cap = self.cap();
        (self.work.iter())
            .filter_map(|work| work.activity(self.now))
            .map(|activity| cap.activity(activity))
            .collect()
    }

    /// What the machine reads of its memory: what the running work holds,
    /// beside memory outside it. The running work's margins that free swap
    /// holds leave their bytes in RAM, as the daemon counts them.
    fn sample(&self) -> HostSample {
        let in_use = self.in_use();
        let margin = self.outside.margin(self.now);
        let outside = self.outside.growth(self.now).saturating_add(margin);
        let reserve = capacity::Reserve {
            covered: self.covered_reserve(),
            lent: capacity::Lent {
                bytes: self.lent_to_builds(),
                to_new_builds: self.cores.reading(&self.settings.overload).has_idle_cores(),
            },
            outside: margin,
        };
        let room = self.memory.work.saturating_sub(in_use);
        HostSample {
            memory: match in_use <= self.memory.work {
                true => MemoryState::Healthy,
                false => MemoryState::Unhealthy,
            },
            memory_room: Some(reserve.room_left(room)),
            disk: None,
            outside_room: Some(self.memory.work.saturating_sub(outside)),
            reserve_short: reserve.short_of(room),
            lent: reserve.lent_room(room),
            paced: self.settings.overload.memory.enabled,
        }
    }

    /// The running commands, in `stops`' order, each with what it holds and
    /// has yet to use, which give their memory back to higher-ranked work.
    fn givers(&self, stops: &StopOrder) -> Vec<Giver> {
        (stops.stops().iter())
            .filter_map(|stop| {
                let (Some(band), stopping::Work::Run(id), Some(_)) =
                    (stop.band, &stop.work, &stop.space)
                else {
                    return None;
                };
                let work = self.work.iter().find(|work| work.arrival.id == *id)?;
                let running = work.running_build(self.cap())?;
                let beside_margin = running.holds - running.margin;
                Some(Giver {
                    margin: running.margin,
                    ends_in: running.ends_in(),
                    settling: work.running_for(self.now)? < SHOWS_SIZE,
                    ..Giver::new(Giving::Run(id.clone()), band, beside_margin)
                })
            })
            .collect()
    }

    /// What admission counts a build at most at: all the machine's work
    /// may use.
    fn cap(&self) -> MachineCap {
        MachineCap::at(self.memory.work)
    }

    /// The memory in use: what the running work holds, and how far memory
    /// outside it grew.
    pub(super) fn in_use(&self) -> u64 {
        self.used().saturating_add(self.outside.growth(self.now))
    }

    /// The memory the running and paused work holds in RAM.
    fn used(&self) -> u64 {
        (self.work.iter())
            .filter(|work| matches!(work.state, State::Running { .. }) || work.paused())
            .map(Work::resident)
            .fold(0, u64::saturating_add)
    }

    /// Count what held back each waiting entry over `step`, and the memory
    /// left free while any waited for memory.
    fn account(&mut self, pass: &Pass, step: Duration) {
        let held = &pass.admission.held;
        let admitted = &pass.admission.admitted;
        let mut memory_waits = false;
        let free = self.memory.work.saturating_sub(self.in_use());
        let agent = self.cores.agent_millicores();
        let demand: u64 = self.demands().iter().sum();
        let idle_cpu = self.cores.capacity().saturating_sub(demand);
        let counted = |work: &&Work| work.admissible() && !work.resuming() && !work.pooled;
        let mut waiting_need = 0;
        for work in self.work.iter().filter(counted) {
            let id = &work.arrival.id;
            if admitted.contains(id) {
                continue;
            }
            waiting_need += work.cpu_need(agent);
            let reason = reason(held.get(id));
            memory_waits |= reason == WaitReason::Memory;
            self.tallies.held(reason, step);
            let room = (
                idle_cpu >= work.cpu_need(agent),
                free >= work.expected().unwrap_or(work.arrival.peak),
            );
            self.tallies
                .waited_with_room((work.arrival.kind, reason), step, room);
            if let Some(held) = held.get(id) {
                self.tallies.held_by(id, held, (self.now, step), room.1);
            }
        }
        if memory_waits {
            self.tallies.idle(free, step);
        }
        let cores = (idle_cpu.min(waiting_need), self.cores.capacity());
        self.tallies.cores_beside_waits(cores, step);
    }

    /// Start the work `pass` admitted, and have the commands it displaced
    /// give their memory back, each pausing where free swap takes it.
    fn apply(&mut self, pass: Pass) {
        let Admission {
            admitted,
            displaced,
            claimants,
            displacing,
            margin_given_way,
            ..
        } = pass.admission;
        for id in &admitted {
            match self.find(id).and_then(|work| work.claim) {
                Some(Claim::Offered { scarcity }) => {
                    self.bid(id, scarcity, displacing.contains(id))
                }
                _ => self.start(id, margin_given_way.get(id).copied()),
            }
        }
        let holds: HashMap<QueueEntryId, CommandHold> = (displaced.iter())
            .filter_map(|giver| match &giver.work {
                Giving::Run(id) => Some((id.clone(), self.hold(id)?)),
                Giving::Agent(_) => None,
            })
            .collect();
        let swap = self.free_swap().unwrap_or(u64::MAX);
        let plan = give_back(&displaced, &holds, swap, &claimants);
        for id in plan.pauses {
            self.pause(&id, u64::MAX);
        }
        for stop in plan.stops {
            self.stop(&stop.id);
        }
    }

    /// What the running command `id` holds, which a pause pushes to swap.
    fn hold(&self, id: &QueueEntryId) -> Option<CommandHold> {
        let work = self.work.iter().find(|work| work.arrival.id == *id)?;
        work.running_for(self.now)?;
        Some(CommandHold {
            resident: work.holds(),
            pausable: true,
        })
    }

    fn find(&mut self, id: &QueueEntryId) -> Option<&mut Work> {
        self.work.iter_mut().find(|work| work.arrival.id == *id)
    }

    /// Whether the estimates of the running work and of `id`, without their
    /// margins, pass the machine's memory together.
    fn estimates_pass_the_limit(&self, id: &QueueEntryId) -> bool {
        let reaches = |work: &Work| {
            let expected = work.estimate.map_or(0, |estimate| {
                let margin = estimate.margin.map_or(0, |margin| margin.memory);
                estimate.memory.saturating_sub(margin)
            });
            expected.max(work.holds())
        };
        let running: u64 = (self.work.iter())
            .filter(|work| work.running() || work.arrival.id == *id)
            .map(reaches)
            .sum();
        running > self.memory.critical
    }

    /// Start the waiting work `id`, or resume it where it stopped, letting
    /// it use no more than `may_use` where its margin gave way.
    fn start(&mut self, id: &QueueEntryId, may_use: Option<u64>) {
        let now = self.now;
        let instant = self.reaction.paging.is_none();
        let forecast = (self.work.iter().find(|work| work.arrival.id == *id))
            .and_then(|work| self.estimator.forecast(&work.arrival));
        let foreseen = self.estimates_pass_the_limit(id);
        let claimed = self.claim_for(id);
        let Some(work) = self.find(id) else {
            return;
        };
        let State::Waiting { since, resumes } = work.state else {
            return;
        };
        let left = match resumes {
            Some(Resume::Paused(left)) => Some(left),
            Some(Resume::Restored(left)) => left,
            None => {
                work.ran = Duration::ZERO;
                work.foreseen = foreseen;
                work.outlook = (forecast.as_ref())
                    .and_then(|forecast| CommandOutlook::of(&work.arrival, forecast));
                work.followed = work
                    .arrival
                    .curve
                    .is_some()
                    .then(|| Followed::new(forecast));
                work.arrival.runs_for
            }
        };
        work.state = State::Running { since: now, left };
        work.claimed = claimed;
        work.after_stop = false;
        work.claim = None;
        work.to_swap = 0;
        work.idle_for = Duration::ZERO;
        if instant {
            work.swapped = 0;
        }
        if may_use.is_some() {
            work.may_use = may_use;
        }
        if work.started {
            return;
        }
        work.started = true;
        if work.pooled {
            self.pooled_events
                .push((id.clone(), PooledEvent::Started(now)));
            return;
        }
        let waited = (
            work.arrival.tier,
            work.arrival.kind,
            now.duration_since(since),
        );
        let agent = work.agent();
        self.tallies.waited(waited);
        self.tallies.started(id, waited.2);
        if agent {
            self.release_followers(id, now);
        }
    }

    /// Pause the running command `id`, keeping what it has left to run.
    fn pause(&mut self, id: &QueueEntryId, bytes: u64) {
        let now = self.now;
        let Some(work) = self.find(id) else {
            return;
        };
        let State::Running { left, .. } = work.state else {
            return;
        };
        let left = left.unwrap_or_default();
        work.state = State::Waiting {
            since: now,
            resumes: Some(Resume::Paused(left)),
        };
        self.tallies.pauses += 1;
        self.swap_out(id, bytes);
    }

    /// Stop the running command `id`, which runs again from its start.
    fn stop(&mut self, id: &QueueEntryId) {
        let now = self.now;
        let Some(work) = self.find(id) else {
            return;
        };
        let (ran, foreseen) = (work.ran, work.foreseen);
        work.start_over(now);
        self.tallies.stops += 1;
        self.tallies.lost(ran, foreseen);
    }
}

/// The space `arrival` runs in, as the ranking reads it.
fn describe(arrival: &Arrival) -> Space {
    Space {
        label: arrival
            .space
            .as_ref()
            .map_or_else(String::new, ToString::to_string),
        priority: Some(arrival.priority),
        tier: arrival.tier,
        steps: Steps::default(),
        created_at: arrival.at,
        awaits_seed: true,
    }
}
