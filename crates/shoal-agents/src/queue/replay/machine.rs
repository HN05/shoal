//! The simulated machine a replay runs: the work that waits and runs, and
//! one admission pass per step through the daemon's own ranking and
//! admission.
use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use shoal_ids::{
    execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::time::UnixTime;
use shoal_schedule::{
    scheduler::Scheduler,
    snapshot::{self, Snapshot, Space, Steps},
    stopping::{self, Running, RunningAgent, RunningJob, RunningRun, StopOrder},
};

use super::estimator::{Ended, Estimator};
use super::report::Tallies;
use super::{Arrival, Memory, Outside, Report, band, ranked, reason};
use crate::capacity::{self, Activity, Footprint, HostSample, JobCost, MachineCap, MemoryState};
use crate::config::overload::Overload;
use crate::queue::dispatch::PAUSE_LIMIT;
use crate::queue::givers::SHOWS_SIZE;
use crate::queue::limits::{self, Admission, JobLimits, Limits, Waiting, Wake};
use crate::queue::target::{CommandHold, Giver, Giving, give_back};
use crate::queue::timeline::{self, Timeline};
use crate::queue::waits::{WaitKind, WaitReason};
use shoal_protocol::runs::{Estimate, EstimateSource, ExpectedDuration};

use pool::Claim;
pub(super) use pool::{Bidding, PooledEvent};

mod outside;
mod pool;
mod protection;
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
    /// It runs since `since`, until `ends` where it ends.
    Running {
        since: UnixTime,
        ends: Option<UnixTime>,
    },
    /// It ran whole from `since` until `ended`.
    Done { since: UnixTime, ended: UnixTime },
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
    /// What admission counts it at, none while its estimate is unknown,
    /// as it last joined the queue.
    estimate: Option<Estimate>,
    /// The bytes an idle machine let it use as its margin gave way, none
    /// where its whole estimate fit.
    may_use: Option<u64>,
    /// Whether protection stopped it since it last ran, so it waits for
    /// healthy readings.
    after_stop: bool,
    /// Where it stands in the hub's pool, for a pooled start or CI job
    /// this machine has yet to start.
    claim: Option<Claim>,
    /// Whether it came from the hub's pool, whose replay counts its wait.
    pooled: bool,
}

impl Work {
    /// Whether it starts an agent, which holds memory as long as it runs.
    fn agent(&self) -> bool {
        matches!(
            self.arrival.kind,
            WaitKind::Launch | WaitKind::Restore | WaitKind::Review
        )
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

    /// How long it is predicted to take, which is how long its recorded
    /// run took, or for a paused command what it has left of that.
    fn runs_for(&self) -> Option<Duration> {
        match self.state {
            State::Waiting {
                resumes: Some(Resume::Paused(left)),
                ..
            } => Some(left),
            _ => self.arrival.runs_for,
        }
    }

    /// The bytes admission counts it at, none while its estimate is
    /// unknown.
    fn expected(&self) -> Option<u64> {
        self.estimate.map(|estimate| estimate.memory)
    }

    /// The bytes it was admitted at, as its run's record counts them: its
    /// estimate, or the less an idle machine let it use.
    fn admitted_at(&self) -> Option<u64> {
        let may_use = |expected: u64| self.may_use.map_or(expected, |may| expected.min(may));
        self.expected().map(may_use)
    }

    /// A job's cost: its estimate, and its recorded run's length.
    fn job_cost(&self) -> JobCost {
        let estimate = self.estimate.map(|estimate| Estimate {
            duration: self.arrival.runs_for.map(|runs_for| ExpectedDuration {
                seconds: runs_for.as_secs(),
                margin: 0,
                source: EstimateSource::Own,
                errors: EstimateSource::Own,
            }),
            ..estimate
        });
        JobCost {
            estimate,
            ..JobCost::default()
        }
    }

    /// When the build ends, as the timeline predicts it at `now` with its
    /// estimate counted at no more than `cap`, none for other work and for
    /// a build that does not run.
    fn running_build(&self, now: UnixTime, cap: MachineCap) -> Option<timeline::Running> {
        let State::Running { ends, .. } = self.state else {
            return None;
        };
        let build = self.measured() || self.arrival.kind == WaitKind::Job;
        let estimate = self.estimate.map(|estimate| cap.estimate(estimate));
        let expected = estimate.map_or(0, |estimate| estimate.memory);
        let margin =
            (estimate.and_then(|estimate| estimate.margin)).map_or(0, |margin| margin.memory);
        build.then(|| timeline::Running {
            margin: capacity::unused_margin(expected, margin, self.arrival.peak),
            holds: expected.max(self.arrival.peak),
            ends_in: ends.map(|ends| ends.duration_since(now)),
        })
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
                memory: Some(arrival.peak),
                outlasting: Some(0),
            },
            WaitKind::Command | WaitKind::SeedBuild => Activity::Measured {
                expected: self.expected(),
                margin: (self.estimate.and_then(|estimate| estimate.margin))
                    .map_or(0, |margin| margin.memory),
                using: arrival.peak,
            },
        })
    }

    /// What its `claim` holds of measured memory, as the daemon counts a
    /// pooled claim: a bid reserves a start's slot or a job that just
    /// started, and a won task's memory is the target set's to make room
    /// for. An offer holds nothing.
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
            (Claim::Bidding { .. }, false) => Activity::Bidding,
            (Claim::Won, true) => Activity::GrantedJob,
            (Claim::Won, false) => Activity::Granted,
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
                by_user: false,
            },
            WaitKind::Launch => limits::Work::Launch { at_once: false },
            WaitKind::Restore => limits::Work::Restore {
                holds_slot: false,
                wake: Wake::Slot,
                by_user: false,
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
    /// paused one at least the peak it holds, as the replay holds it from
    /// its start.
    fn footprint(&self) -> Option<Footprint> {
        let paused = matches!(
            self.state,
            State::Waiting {
                resumes: Some(Resume::Paused(_)),
                ..
            }
        );
        let estimated = self.estimate.as_ref().map(Footprint::of);
        match paused {
            true => Some(estimated.unwrap_or_default().at_least(self.arrival.peak)),
            false => estimated,
        }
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
            },
            (WaitKind::Review | WaitKind::Command, space) => snapshot::Work::OneShot { space },
            (WaitKind::SeedBuild, _) => snapshot::Work::SeedBuild,
        }
    }
}

/// The work of a replay and the memory it runs in, at one moment.
pub(super) struct Machine {
    pub(super) now: UnixTime,
    memory: Memory,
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
}

/// What one admission pass decided.
struct Pass {
    admission: Admission,
}

impl Machine {
    pub(super) fn new(
        (memory, outside): (Memory, Outside),
        arrivals: Vec<Arrival>,
        estimator: Estimator,
        start: UnixTime,
    ) -> Self {
        Self {
            now: start,
            memory,
            outside: outside::Followed::new(outside),
            ahead: arrivals.into(),
            work: Vec::new(),
            pooled_events: Vec::new(),
            spaces: HashMap::new(),
            estimator,
            tallies: Tallies::new(start),
        }
    }

    /// Whether nothing is left to happen: all work arrived, none waits,
    /// what runs runs until the replay ends, and memory outside Shoal no
    /// longer changes beside it.
    pub(super) fn settled(&self) -> bool {
        self.ahead.is_empty()
            && (self.work.iter()).all(|work| match work.state {
                State::Waiting { .. } => false,
                State::Running { ends, .. } => ends.is_none(),
                State::Done { .. } => true,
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
        self.end_long_pauses();
        self.protect(scheduler);
        let pass = self.pass(scheduler);
        self.account(&pass, step);
        self.apply(pass);
        self.now = self.now + step;
    }

    pub(super) fn report(self) -> Report {
        let unstarted = (self.work.iter())
            .filter(|work| !work.started && !work.pooled)
            .count()
            + self.ahead.len();
        self.tallies.report(self.now, unstarted)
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
            may_use: None,
            arrival,
            state: State::queued(since),
            started: false,
            after_stop: false,
            pooled: claim.is_some(),
            claim,
        });
    }

    /// End the runs whose time has come, each a whole run of its key.
    fn finish(&mut self) {
        for work in &mut self.work {
            if let State::Running {
                since,
                ends: Some(ends),
            } = work.state
                && ends <= self.now
            {
                work.state = State::Done {
                    since,
                    ended: self.now,
                };
                self.tallies.finished += usize::from(!work.pooled);
                if work.pooled {
                    let ended = PooledEvent::Ended(self.now);
                    self.pooled_events.push((work.arrival.id.clone(), ended));
                }
                let ran = (self.now, self.now.duration_since(since));
                (self.estimator).ended(&work.arrival, work.admitted_at(), ran, Ended::Whole);
            }
        }
    }

    /// Stop each command paused for longer than the daemon lets a pause
    /// last; it runs again from its start once it fits.
    fn end_long_pauses(&mut self) {
        for work in &mut self.work {
            if let State::Waiting {
                since,
                resumes: Some(Resume::Paused(_)),
            } = work.state
                && since + PAUSE_LIMIT <= self.now
            {
                work.state = State::queued(self.now);
                self.tallies.stops += 1;
            }
        }
    }

    /// One admission pass over the waiting work, ranked by `scheduler`.
    fn pass(&self, scheduler: &dyn Scheduler) -> Pass {
        let snapshot = self.snapshot();
        let (order, ranks) = ranked(scheduler, &snapshot);
        let by_id: HashMap<&QueueEntryId, &Work> = (self.work.iter())
            .filter(|work| work.admissible())
            .map(|work| (&work.arrival.id, work))
            .collect();
        let waiting: Vec<Waiting> = (order.iter())
            .filter_map(|id| {
                let work = by_id.get(id)?;
                Some(Waiting {
                    id: id.clone(),
                    repository: None,
                    work: work.weighed(),
                    light: work.arrival.light,
                    band: band(ranks.get(id)),
                })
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
        let entries = (self.work.iter().enumerate())
            .filter(|(_, work)| work.admissible())
            .filter_map(|(arrival, work)| {
                let State::Waiting { since, .. } = work.state else {
                    return None;
                };
                Some(snapshot::Entry {
                    id: work.arrival.id.clone(),
                    name: work.arrival.id.to_string(),
                    priority: Some(work.arrival.priority),
                    work: work.ranked_work(),
                    queued_at: since,
                    arrival,
                    repository: work.arrival.repository.clone(),
                    areas: Vec::new(),
                    scarcity: work.scarcity(),
                })
            })
            .collect();
        Snapshot {
            entries,
            spaces: self.spaces.clone(),
            running: self.running(),
            ..Snapshot::default()
        }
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
        let activities: Vec<Activity> = (self.work.iter())
            .filter_map(|work| work.activity(self.now))
            .map(|activity| cap.activity(activity))
            .collect();
        let sample = self.sample();
        let overload = Overload::default();
        let counted = || capacity::Agents::count(activities.iter().copied());
        let room = capacity::room(&sample, counted(), &overload);
        let running = |kind: fn(&Work) -> bool| {
            (self.work.iter())
                .filter(|work| kind(work) && work.running_for(self.now).is_some())
                .count()
        };
        let claimed_jobs = self.work.iter().filter(|work| work.claims_job()).count();
        Limits {
            jobs: JobLimits {
                running: (running(|work| work.arrival.kind == WaitKind::Job) + claimed_jobs) as u32,
                ..JobLimits::default()
            },
            givers: self.givers(stops),
            cap,
            margin_pool: counted().margin_reserve,
            budget: capacity::budget(&sample, counted(), &overload),
            timeline: Timeline {
                now: self.now,
                running: (self.work.iter())
                    .filter_map(|work| work.running_build(self.now, cap))
                    .collect(),
                swap: 0,
            },
            ..Limits::new(room, capacity::measured_room(&sample, counted(), &overload))
        }
    }

    /// What the machine reads of its memory: what the running work holds,
    /// beside memory outside it.
    fn sample(&self) -> HostSample {
        let in_use = self.in_use();
        let margin = self.outside.margin(self.now);
        let outside = self.outside.growth(self.now).saturating_add(margin);
        HostSample {
            memory: match in_use <= self.memory.work {
                true => MemoryState::Healthy,
                false => MemoryState::Unhealthy,
            },
            memory_room: Some(
                self.memory
                    .work
                    .saturating_sub(in_use.saturating_add(margin)),
            ),
            disk: None,
            outside_room: Some(self.memory.work.saturating_sub(outside)),
            reserve_short: margin.saturating_sub(self.memory.work.saturating_sub(in_use)),
        }
    }

    /// The running commands, in `stops`' order, each with what it holds and
    /// has yet to use, which give their memory back to higher-ranked work.
    fn givers(&self, stops: &StopOrder) -> Vec<Giver> {
        let running =
            (self.work.iter()).filter_map(|work| work.running_build(self.now, self.cap()));
        let pool = capacity::pooled_margin(running.map(|running| running.margin));
        (stops.stops().iter())
            .filter_map(|stop| {
                let (Some(band), stopping::Work::Run(id), Some(_)) =
                    (stop.band, &stop.work, &stop.space)
                else {
                    return None;
                };
                let work = self.work.iter().find(|work| work.arrival.id == *id)?;
                let running = work.running_build(self.now, self.cap())?;
                // Its margin gives back only what it releases of the pool.
                let gives = running.holds - running.margin
                    + capacity::released_from_pool(pool, running.margin);
                Some(Giver {
                    ends_in: running.ends_in,
                    settling: work.running_for(self.now)? < SHOWS_SIZE,
                    ..Giver::new(Giving::Run(id.clone()), band, gives)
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

    /// The memory the running work holds.
    fn used(&self) -> u64 {
        (self.work.iter())
            .filter(|work| matches!(work.state, State::Running { .. }))
            .map(|work| work.arrival.peak)
            .fold(0, u64::saturating_add)
    }

    /// Count what held back each waiting entry over `step`, and the memory
    /// left free while any waited for memory.
    fn account(&mut self, pass: &Pass, step: Duration) {
        let held = &pass.admission.held;
        let admitted = &pass.admission.admitted;
        let mut memory_waits = false;
        let counted = |work: &&Work| work.admissible() && !work.resuming() && !work.pooled;
        for work in self.work.iter().filter(counted) {
            let id = &work.arrival.id;
            if admitted.contains(id) {
                continue;
            }
            let reason = reason(held.get(id));
            memory_waits |= reason == WaitReason::Memory;
            self.tallies.held(reason, step);
        }
        if memory_waits {
            let free = self.memory.work.saturating_sub(self.in_use());
            self.tallies.idle(free, step);
        }
    }

    /// Start the work `pass` admitted, and have the commands it displaced
    /// give their memory back, each pausing, since the replay's swap takes
    /// every pause.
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
        let plan = give_back(&displaced, &holds, u64::MAX, &claimants);
        for id in plan.pauses {
            self.pause(&id);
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
            resident: work.arrival.peak,
            pausable: true,
        })
    }

    fn find(&mut self, id: &QueueEntryId) -> Option<&mut Work> {
        self.work.iter_mut().find(|work| work.arrival.id == *id)
    }

    /// Start the waiting work `id`, or resume it where it stopped, letting
    /// it use no more than `may_use` where its margin gave way.
    fn start(&mut self, id: &QueueEntryId, may_use: Option<u64>) {
        let now = self.now;
        let Some(work) = self.find(id) else {
            return;
        };
        let State::Waiting { since, resumes } = work.state else {
            return;
        };
        let runs_for = match resumes {
            Some(Resume::Paused(left)) => Some(left),
            Some(Resume::Restored(left)) => left,
            None => work.arrival.runs_for,
        };
        work.state = State::Running {
            since: now,
            ends: runs_for.map(|runs_for| now + runs_for),
        };
        work.after_stop = false;
        work.claim = None;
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
        self.tallies.waited(waited);
    }

    /// Pause the running command `id`, keeping what it has left to run.
    fn pause(&mut self, id: &QueueEntryId) {
        let now = self.now;
        let Some(work) = self.find(id) else {
            return;
        };
        let State::Running { ends, .. } = work.state else {
            return;
        };
        let left = ends.map_or(Duration::ZERO, |ends| ends.duration_since(now));
        work.state = State::Waiting {
            since: now,
            resumes: Some(Resume::Paused(left)),
        };
        self.tallies.pauses += 1;
    }

    /// Stop the running command `id`, which runs again from its start.
    fn stop(&mut self, id: &QueueEntryId) {
        let now = self.now;
        let Some(work) = self.find(id) else {
            return;
        };
        work.state = State::queued(now);
        self.tallies.stops += 1;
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
        awaits_seed: false,
    }
}
