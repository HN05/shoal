//! Admission limits, and which waiting entries fit them beside the slots in
//! use.
use shoal_ids::repository_ids::RepositoryId;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::Result;

use super::{
    Grant,
    concurrency::{self, JobsOfBuilds},
    slots::Slot,
    state::{AdmittedOneShot, Counting, OneShotWork},
    target::{Budget, BudgetRoom, Cost, Giver, Overrun},
    timeline::{Booking, Pass, Timeline},
};
use crate::Agents;
use crate::capacity;
use crate::capacity::Activity;
use crate::capacity::MachineCap;
use crate::capacity::Unfit;
use crate::config;
use crate::config::MachineLimit;
use crate::config::RunLimit;
use crate::config::overload::Overload;
use crate::daemon::Daemon;
use crate::model::{HeldBy, HoldCause};
use crate::outside_memory;
use crate::time::UnixTime;
use rooms::{Rooms, light_hold};
use shoal_curves::Profile;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::rank::Band;

/// The machine's agent limits and each repository's. Every start but a
/// light agent's fits what measured memory and disk leave; a number caps
/// the count on top of that.
#[derive(Debug)]
pub struct Limits {
    /// `machine.max_heavy_agents` when a number.
    pub global: Option<u32>,
    /// What measured memory and disk leave for an agent's start.
    pub room: capacity::Room,
    /// What measured memory and disk leave for a job's, a command's or a
    /// seed build's start.
    pub measured: capacity::Room,
    pub repositories: HashMap<RepositoryId, Option<u32>>,
    pub jobs: JobLimits,
    /// The running work that gives its memory back to higher-ranked work,
    /// in stop order.
    pub givers: Vec<Giver>,
    /// The memory the target set fills, where readings leave a number of
    /// bytes free.
    pub budget: Option<capacity::Budget>,
    /// What the running work's predicted curves leave beyond its
    /// reservations in each step ahead.
    pub relief: Profile,
    /// How far, and for how long, the work admission plans may run past
    /// the memory free below the warning threshold.
    pub allowance: Overrun,
    /// What each waiting command or seed build whose key's runs predict it
    /// is expected to hold in each step from its start.
    pub profiles: HashMap<QueueEntryId, Profile>,
    /// The pooled starts and CI jobs the hub granted this machine that
    /// have yet to start, which take their memory of the target set ahead
    /// of the waiting entries, so running work below their band makes room
    /// for them.
    pub won: Vec<Won>,
    /// Whether a pass waits for the next reading after a start, as it does
    /// while memory protection reads memory. Otherwise each start takes its
    /// share of the rooms, and the rest of the pass fills what is left.
    pub paced: bool,
    /// The running builds, with when each is predicted to end.
    pub timeline: Timeline,
    /// What admission counts a build's memory at most at.
    pub cap: MachineCap,
    /// The running builds' margins, pooled as [`capacity::pooled_margin`]
    /// says, which a waiting build's margin joins.
    pub margin_pool: u64,
    /// What holds every heavy start on the machine, which the pass records.
    pub held_machine: Option<HoldCause>,
    pub jobs_of_builds: JobsOfBuilds,
}

/// What one measure of the machine read: its sample, and the memory reading
/// it took that from.
struct Measured {
    sample: capacity::HostSample,
    memory: capacity::MemoryRead,
    /// What free swap on disk may hold of the running work's
    /// reservations as the sample read it.
    swap: SwapCover,
}

/// A pooled start or CI job the hub granted this machine, which has yet to
/// start. One whose launch or job waits among the entries goes by that
/// entry's ID, which then claims nothing more.
#[derive(Debug, Clone, PartialEq)]
pub struct Won {
    pub id: QueueEntryId,
    pub band: Band,
    /// What a CI job is expected to use; none for a start, which takes an
    /// agent's start.
    pub job: Option<capacity::JobCost>,
}

impl Won {
    /// `self` as admission counts it under `cap`: a job at no more than the
    /// machine's work may use, as its offer was.
    fn capped(&self, cap: MachineCap) -> Self {
        Self {
            job: self.job.map(|cost| cap.cost(cost)),
            ..self.clone()
        }
    }
}

/// The machine's limits on CI jobs, which agents' limits do not count.
#[derive(Debug, Default)]
pub struct JobLimits {
    /// The jobs starting or running.
    pub running: u32,
    /// `machine.max_jobs` when a number.
    pub fixed: Option<u32>,
    /// The machine's busy CPU against the level a further job waits at,
    /// under `dynamic`.
    pub cpu: Option<capacity::Cpu>,
}

impl JobLimits {
    /// Whether a CI job running holds back another: a number caps their
    /// count, and `dynamic` holds a further one for the busy CPU.
    fn gates_jobs_beside(&self) -> bool {
        self.fixed.is_some() || self.cpu.is_some()
    }
}

impl Limits {
    /// Limits that cap no count, where measured memory and disk leave `room`
    /// for an agent's start and `measured` for a job's, a command's or a
    /// seed build's.
    pub fn new(room: capacity::Room, measured: capacity::Room) -> Self {
        Self {
            global: None,
            room,
            measured,
            repositories: HashMap::new(),
            jobs: JobLimits::default(),
            givers: Vec::new(),
            budget: None,
            relief: Profile::default(),
            allowance: Overrun::default(),
            profiles: HashMap::new(),
            won: Vec::new(),
            paced: true,
            timeline: Timeline::default(),
            cap: MachineCap::default(),
            margin_pool: 0,
            held_machine: None,
            jobs_of_builds: JobsOfBuilds::default(),
        }
    }

    fn repository(&self, id: &RepositoryId) -> Option<u32> {
        self.repositories.get(id).copied().flatten()
    }
}

/// What a waiting entry starts, as admission sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Work {
    /// A launch. One whose start asked to start it `at_once` waits only
    /// until its setup lets it, when that start takes it past the limits.
    Launch { at_once: bool },
    /// A CI job expected to use `cost`.
    Job { cost: capacity::JobCost },
    /// A one-shot run. One protection stopped waits for healthy readings
    /// `after_stop`.
    OneShot { after_stop: bool },
    /// A command or seed build expected to use `expected` bytes, none while
    /// its estimate is unknown, and to take `runs_for`, none while that is
    /// unknown; one protection stopped waits for healthy readings
    /// `after_stop`. `footprint` is all it uses once it runs, which a
    /// paused command's `expected` leaves what it holds out of.
    Measured {
        expected: Option<u64>,
        footprint: Option<capacity::Footprint>,
        runs_for: Option<Duration>,
        after_stop: bool,
    },
    /// A stopped agent's restore. `holds_slot` says its agent keeps its slot
    /// while it waits, as one whose wrapper waits for healthy readings does.
    /// `by_user` says the user asked for it directly, by a message, an
    /// attach or their own `shoal resume`.
    Restore {
        holds_slot: bool,
        wake: Wake,
        by_user: bool,
    },
    /// A start the hub's pool offers this machine, which admission weighs
    /// as a heavy launch and holds a slot for while the machine bids. Its
    /// bid takes only memory no running work holds, so it displaces
    /// nothing until the hub grants it.
    Pooled,
    /// A CI job the hub's pool offers this machine, expected to use
    /// `cost`, which admission weighs as a job and holds a job's room for
    /// while the machine bids, displacing nothing as [`Work::Pooled`] does.
    PooledJob { cost: capacity::JobCost },
}

impl Work {
    /// The job, command or seed build `self` as admission counts it under
    /// `cap`, and whether that cut its memory.
    fn capped(self, cap: MachineCap) -> (Self, bool) {
        match self {
            Work::Measured {
                expected: Some(expected),
                footprint,
                runs_for,
                after_stop,
            } => {
                let work = Work::Measured {
                    expected: Some(cap.memory(expected)),
                    footprint: footprint.map(|footprint| footprint.capped(cap)),
                    runs_for,
                    after_stop,
                };
                (work, cap.caps(expected))
            }
            Work::Job { cost } | Work::PooledJob { cost } => {
                let capped = cost.memory().is_some_and(|memory| cap.caps(memory));
                let cost = cap.cost(cost);
                let work = match self {
                    Work::PooledJob { .. } => Work::PooledJob { cost },
                    _ => Work::Job { cost },
                };
                (work, capped)
            }
            work => (work, false),
        }
    }

    /// What a job's, command's or seed build's estimate adds for how far
    /// its predictions miss, none for other work.
    fn margin(self) -> u64 {
        match self {
            Work::Measured {
                expected: Some(expected),
                footprint: Some(footprint),
                ..
            } => (footprint.whole - footprint.central).min(expected),
            Work::Job { cost } | Work::PooledJob { cost } => {
                let margin = cost.estimate.and_then(|estimate| estimate.margin);
                margin.map_or(0, |margin| margin.memory)
            }
            _ => 0,
        }
    }

    /// The job, command or seed build `self` counted at what its margin
    /// adds to the running builds' margins, pooled into `pool`, rather
    /// than at the whole of it.
    fn pooled(self, pool: u64) -> Self {
        let margin = self.margin();
        let added = capacity::added_to_pool(pool, margin);
        let pooled = |memory: u64| (memory.saturating_sub(margin)).saturating_add(added);
        match self {
            Work::Measured {
                expected,
                footprint,
                runs_for,
                after_stop,
            } => Work::Measured {
                expected: expected.map(pooled),
                footprint,
                runs_for,
                after_stop,
            },
            Work::Job { cost } => Work::Job {
                cost: pooled_cost(cost, pool),
            },
            Work::PooledJob { cost } => Work::PooledJob {
                cost: pooled_cost(cost, pool),
            },
            work => work,
        }
    }

    /// What the job, command or seed build `self` claims of the target
    /// set, whose budget pools its margin; none while its estimate is
    /// unknown, and for other work.
    fn claim_cost(self) -> Option<Cost> {
        let margin = self.margin();
        let expected = match self {
            Work::Measured { expected, .. } => expected?,
            Work::Job { cost } | Work::PooledJob { cost } => cost.memory()?,
            _ => return None,
        };
        Some(Cost {
            central: Profile::flat(expected.saturating_sub(margin)),
            margin,
        })
    }

    /// Whether it is a job, command or seed build rather than an agent.
    fn is_build(self) -> bool {
        matches!(
            self,
            Work::Measured { .. } | Work::Job { .. } | Work::PooledJob { .. }
        )
    }

    /// How long a job, command or seed build is expected to take, none
    /// while that is unknown, and for an agent, which holds its memory
    /// without end.
    fn runs_for(self) -> Option<Duration> {
        match self {
            Work::Measured { runs_for, .. } => runs_for,
            Work::Job { cost } | Work::PooledJob { cost } => {
                cost.estimate.and_then(|estimate| estimate.runs_for())
            }
            Work::Launch { .. } | Work::OneShot { .. } | Work::Restore { .. } | Work::Pooled => {
                None
            }
        }
    }

    fn passes_waiting_builds(self) -> bool {
        matches!(
            self,
            Work::Launch { at_once: true }
                | Work::OneShot { .. }
                | Work::Restore { by_user: true, .. }
                | Work::Restore {
                    wake: Wake::Merge,
                    ..
                }
        )
    }

    /// Whether it waits for healthy readings after a stop.
    pub fn waits_for_recovery(self) -> bool {
        matches!(
            self,
            Work::Restore {
                wake: Wake::Recovery { .. },
                ..
            } | Work::OneShot { after_stop: true }
                | Work::Measured {
                    after_stop: true,
                    ..
                }
        )
    }
}

/// What a queued restore waits for besides a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// Sustained healthy readings, for an agent load or disk space stopped
    /// mid-turn, or one the OOM killer ended once any update it waits for
    /// came. `keeps_slot` says its waiting wrapper keeps the agent's slot, as
    /// after a stop mid-turn.
    Recovery { keeps_slot: bool },
    /// An update for an agent stopped between turns, which holds no slot
    /// meanwhile; `due` once one waits.
    Update { due: bool },
    /// An idle agent has a pending PR merge or merge run result.
    Merge,
    /// Only a free slot, for a restore `shoal resume` asked for or an agent
    /// stopped mid-turn otherwise, which holds none meanwhile.
    Slot,
}

impl Wake {
    /// What admits a restore with this wake: the recovery `epoch` its
    /// healthy readings used up, when it needs them.
    pub fn grant(self, epoch: Option<u64>) -> Option<Grant> {
        match self {
            Wake::Recovery { .. } => epoch.map(Grant::Recovery),
            Wake::Update { .. } | Wake::Merge => Some(Grant::Update),
            Wake::Slot => Some(Grant::Queue),
        }
    }

    /// Whether what the restore waits for besides a slot has come, so only
    /// admission holds it back: for [`Wake::Recovery`], once healthy
    /// readings were `recovered`.
    pub fn has_come(self, recovered: bool) -> bool {
        match self {
            Wake::Recovery { .. } => recovered,
            Wake::Update { due } => due,
            Wake::Slot | Wake::Merge => true,
        }
    }
}

/// A queued entry and the repository it starts an agent in.
#[derive(Clone)]
pub struct Waiting {
    pub id: QueueEntryId,
    /// The repository of its space; none for a chat without one.
    pub repository: Option<RepositoryId>,
    pub work: Work,
    /// Whether it starts a light agent, which needs neither a slot nor room.
    pub light: bool,
    /// The band it ranks in.
    pub band: Band,
}

/// Why the machine's limits never admit a waiting launch, whatever frees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unadmittable {
    /// `machine.max_heavy_agents` is 0, so no heavy agent starts.
    NoHeavyAgents,
}

impl Unadmittable {
    /// The error its failed launch keeps, which says what lets it start.
    pub fn error(self) -> &'static str {
        match self {
            Unadmittable::NoHeavyAgents => {
                "its machine admits no heavy agent, since its `machine.max_heavy_agents` is 0; \
                 a higher limit there lets it start, or `shoal move --machine` takes the space \
                 to a machine that admits heavy agents, where `shoal start --in` starts it"
            }
        }
    }
}

/// What one admission pass decided.
#[derive(Debug, Default)]
pub struct Admission {
    /// The waiting entries that fit, in queue order.
    pub admitted: Vec<QueueEntryId>,
    /// The running work that falls out of the target set, which gives its
    /// memory back.
    pub displaced: Vec<Giver>,
    /// The entries that took memory of the target set, each with its band:
    /// displaced work gives its memory back while any of a higher band
    /// lives. A pooled start's bid is none, since it displaces nothing.
    pub claimants: Vec<(QueueEntryId, Band)>,
    /// The admitted pooled starts this machine starts only by displacing
    /// running work, as its bid says.
    pub displacing: HashSet<QueueEntryId>,
    /// The pooled starts the hub granted this machine that the pass made
    /// room for, which stand as granted.
    pub won: Vec<QueueEntryId>,
    /// What held back each other entry the pass could have started.
    pub held: HashMap<QueueEntryId, HeldBy>,
    /// The launches the limits never admit, which fail rather than wait.
    pub unadmittable: Vec<(QueueEntryId, Unadmittable)>,
    /// What an agent's start is counted at, where admission measures
    /// memory.
    pub agent_memory: Option<u64>,
    /// What held every heavy start on the machine.
    pub held_machine: Option<HoldCause>,
    /// The admitted builds that passed the booking of a build ranked above
    /// them, as predicted to end first: a command among them gives way to
    /// it once it runs past that.
    pub backfilled: Vec<QueueEntryId>,
    /// The admitted builds that an idle machine starts only as their
    /// margins give way to memory outside Shoal, each with the bytes that
    /// memory leaves it, which is all it may use.
    pub margin_given_way: HashMap<QueueEntryId, u64>,
    pub grants: concurrency::Grants,
}

impl Admission {
    /// Admit the build `entry`, which fit as `fit` says.
    fn admit_build(&mut self, entry: &Waiting, fit: &BuildFit) {
        if fit.pass == Some(Pass::EndsFirst) {
            self.backfilled.push(entry.id.clone());
        }
        if let Some(may_use) = fit.may_use {
            self.margin_given_way.insert(entry.id.clone(), may_use);
        }
        self.admitted.push(entry.id.clone());
    }

    fn hold(&mut self, entry: &Waiting, held: Unfit) {
        if let Some(held) = held {
            self.held.insert(entry.id.clone(), held);
        }
    }
}

/// The waiting entries that fit, in queue order, and what holds back the
/// others. `occupied` holds one repository ID per used slot, none for a chat
/// without one. `docs/design/queue.md` gives the rules each kind of entry
/// meets.
pub fn admit(
    occupied: &[Option<RepositoryId>],
    waiting: &[Waiting],
    limits: &Limits,
    recovered: bool,
) -> Admission {
    let mut pass = AdmissionPass::new(occupied, limits, recovered);
    for entry in admission_order(waiting, &limits.won) {
        match entry.work {
            Work::Measured { .. } | Work::Job { .. } | Work::PooledJob { .. } => {
                pass.admit_build(entry)
            }
            Work::Launch { .. } | Work::OneShot { .. } | Work::Restore { .. } | Work::Pooled => {
                pass.admit_agent(entry)
            }
        }
    }
    pass.finish()
}

/// The entries of `waiting` in the order a pass weighs them: the tasks
/// the hub granted this machine, among `won`, first, since they waited
/// their turn as offers already, then the others in queue order.
fn admission_order<'a>(waiting: &'a [Waiting], won: &[Won]) -> impl Iterator<Item = &'a Waiting> {
    let granted = |entry: &&Waiting| won.iter().any(|won| won.id == entry.id);
    let (first, rest): (Vec<&Waiting>, Vec<&Waiting>) = waiting.iter().partition(granted);
    first.into_iter().chain(rest)
}

/// One admission pass as it weighs the waiting entries in rank order: the
/// slots, jobs and rooms its starts take, the target set's budget and the
/// booking of the builds that wait.
struct AdmissionPass<'a> {
    limits: &'a Limits,
    /// The heavy slots in use, machine-wide and by repository.
    total: usize,
    used: HashMap<RepositoryId, usize>,
    jobs: u32,
    rooms: Rooms,
    target: Target,
    /// How each won job fits beside memory outside Shoal and in its claim.
    won_fits: HashMap<QueueEntryId, WonFit>,
    builds: Builds<'a>,
    /// The margins of the running builds and of those the pass started,
    /// pooled.
    margin_pool: u64,
    /// Whether healthy readings let one stopped run start this pass.
    recovered: bool,
    admission: Admission,
}

impl<'a> AdmissionPass<'a> {
    fn new(occupied: &[Option<RepositoryId>], limits: &'a Limits, recovered: bool) -> Self {
        let mut used: HashMap<RepositoryId, usize> = HashMap::new();
        for repository in occupied.iter().flatten() {
            *used.entry(repository.clone()).or_default() += 1;
        }
        let mut target = Target::new(limits);
        let mut admission = Admission::default();
        let mut won_fits = HashMap::new();
        for won in &limits.won {
            let won = won.capped(limits.cap);
            // Check outside memory before the claim, which could displace
            // running work for a job that cannot start.
            let fit = won_beside_outside(&limits.measured, &won).and_then(|may_use| {
                let claim = target.claim_won(&won);
                claim.map_err(|held| target.held_after_claim(Some(held)))?;
                Ok(may_use)
            });
            won_fits.insert(won.id.clone(), fit);
            admission.won.push(won.id.clone());
        }
        Self {
            limits,
            total: occupied.len(),
            used,
            jobs: limits.jobs.running,
            rooms: Rooms::new(
                (limits.room.clone(), limits.measured.clone()),
                (&limits.relief, limits.allowance),
                limits.paced,
            ),
            target,
            won_fits,
            builds: Builds::new(&limits.timeline, limits.jobs.gates_jobs_beside()),
            margin_pool: limits.margin_pool,
            recovered,
            admission,
        }
    }

    /// Weigh the job, command or seed build `entry`, counted at no more
    /// than the machine's work may use.
    fn admit_build(&mut self, entry: &Waiting) {
        let (work, capped) = entry.work.capped(self.limits.cap);
        let entry = &Waiting {
            work: work.pooled(self.margin_pool),
            ..entry.clone()
        };
        let discount = work.margin() - capacity::added_to_pool(self.margin_pool, work.margin());
        match self.weigh_build(entry, (discount, work.claim_cost())) {
            Ok(Weighed::Started) => {
                self.margin_pool = capacity::pooled_margin([self.margin_pool, work.margin()]);
                self.builds.started_margins.push(work.margin());
            }
            Ok(Weighed::LeftOut) => {}
            Err(held) => {
                let held = held.map(|held| needs_whole_machine(held, capped));
                self.admission.hold(entry, held);
            }
        }
    }

    /// Weigh the build `entry`: it starts where it fits and passes any
    /// booking, and otherwise waits for what this returns, booking its
    /// start where it is the first to wait for memory. Its cost is pooled
    /// beside the running builds' margins, which `discount` takes off its
    /// own; a booking counts it whole, since the pool may have shrunk by
    /// then.
    fn weigh_build(
        &mut self,
        entry: &Waiting,
        (discount, claim): (u64, Option<Cost>),
    ) -> Result<Weighed, Unfit> {
        let (memory, after_stop, slotted) = match entry.work {
            Work::Measured {
                expected,
                after_stop,
                ..
            } => (expected, after_stop, false),
            Work::Job { cost } | Work::PooledJob { cost } => (cost.memory(), false, true),
            _ => return Ok(Weighed::LeftOut),
        };
        if after_stop && !self.recovered {
            return Ok(Weighed::LeftOut);
        }
        let whole = memory.map(|memory| memory + discount);
        let profile = memory.map(|memory| self.target.profile(entry, memory, claim.as_ref()));
        let fit = (self.build_fit(entry, (discount, claim)))
            .map_err(|held| (self.builds).held((whole, slotted, entry.band), *held))?;
        self.builds.passed(fit.pass);
        self.rooms.start((memory, profile.as_ref()), slotted);
        // A won job's claim counted it already.
        let won = self.admission.won.contains(&entry.id);
        self.jobs += u32::from(slotted && !won);
        if fit.displaces {
            self.admission.displacing.insert(entry.id.clone());
        }
        self.recovered &= !after_stop;
        self.admission.admit_build(entry, &fit);
        Ok(Weighed::Started)
    }

    /// What holds back the build `entry`, or how it fits, where a booking
    /// counts `discount` more of it, and the target set's budget pools the
    /// margin of its `claim`.
    fn build_fit(
        &mut self,
        entry: &Waiting,
        (discount, claim): (u64, Option<Cost>),
    ) -> Result<BuildFit, Box<Held>> {
        let (builds, target, rooms) = (&self.builds, &mut self.target, &self.rooms);
        match entry.work {
            Work::Measured {
                expected,
                footprint,
                runs_for,
                ..
            } => measured_fit(
                (builds, target, rooms),
                entry,
                (expected, footprint, runs_for),
                (discount, claim),
            ),
            Work::Job { cost } | Work::PooledJob { cost } => {
                let won = (self.admission.won.contains(&entry.id))
                    .then(|| self.won_fits.get(&entry.id).cloned().unwrap_or(Ok(None)));
                let jobs = (&self.limits.jobs, self.jobs);
                job_fits(
                    (builds, target, rooms),
                    jobs,
                    (entry, cost),
                    (won, discount, claim),
                )
            }
            _ => Ok(BuildFit::default()),
        }
    }

    /// Weigh the agent's start, one-shot run or pooled start `entry`.
    fn admit_agent(&mut self, entry: &Waiting) {
        let Some(own) = self.own_slots(entry) else {
            return;
        };
        if entry.light {
            match light_hold(&self.limits.room) {
                Some(held) => self.admission.hold(entry, Some(held)),
                None => self.admission.admitted.push(entry.id.clone()),
            }
            return;
        }
        if let Some(never) = never_admits(self.limits, entry.work) {
            self.admission.unadmittable.push((entry.id.clone(), never));
            return;
        }
        let won = self.admission.won.contains(&entry.id);
        let displaces = match self.agent_fit(entry, own, won) {
            Ok(displaces) => displaces,
            Err(held) => {
                self.admission.hold(entry, held);
                return;
            }
        };
        self.start_agent(entry, own, displaces);
    }

    /// How many of the used slots are `entry`'s own already, none where the
    /// pass leaves it out: a restore that waits for an update, or a stopped
    /// run while healthy readings have not recovered.
    fn own_slots(&self, entry: &Waiting) -> Option<usize> {
        match entry.work {
            Work::OneShot { after_stop: true } if !self.recovered => None,
            // A won start's claim holds the slot its launch takes over.
            Work::Launch { .. } => Some(usize::from(self.admission.won.contains(&entry.id))),
            Work::OneShot { .. } | Work::Pooled => Some(0),
            Work::Restore {
                wake: Wake::Slot | Wake::Merge | Wake::Update { due: true },
                ..
            } => Some(0),
            Work::Restore {
                wake: Wake::Update { due: false },
                ..
            } => None,
            // A won hand-over's claim holds the slot its restore takes over.
            Work::Restore { .. } if self.admission.won.contains(&entry.id) => Some(1),
            Work::Restore { .. } if !self.recovered => None,
            Work::Restore { holds_slot, .. } => Some(usize::from(holds_slot)),
            Work::Job { .. } | Work::PooledJob { .. } | Work::Measured { .. } => None,
        }
    }

    /// What holds back the heavy agent `entry`, `own` of whose slots it
    /// holds already, or whether its start displaces running work: a build
    /// that waits ranked above it, a count, memory and the rooms. One the
    /// hub `won` for this machine claimed its memory already.
    fn agent_fit(&mut self, entry: &Waiting, own: usize, won: bool) -> Result<bool, Unfit> {
        if starts_in_won_slot(entry.work, won) {
            self.rooms.fits_agent_without_more_memory()?;
            return Ok(false);
        }
        if self.builds.waiting && !won && !entry.work.passes_waiting_builds() {
            return Err(Some(HeldBy::BehindBuild));
        }
        // A one-shot run, such as a review, holds no heavy slot, so no count
        // limits it. An entry a count holds takes no memory from other work,
        // and waits for a slot, which making room frees whatever memory holds
        // it too.
        if !matches!(entry.work, Work::OneShot { .. })
            && let Some(held) = self.full_limit(entry, own)
        {
            return Err(Some(held));
        }
        let displaces = match entry.work {
            _ if won => false,
            Work::Pooled => self.target.bid(entry, None).map_err(Some)?,
            _ => match self.target.claim(entry, None) {
                Some(held) => return Err(Some(held)),
                None => false,
            },
        };
        agent_fits(&self.rooms, displaces)?;
        Ok(displaces)
    }

    /// The count the agent's start of `entry` would exceed, `own` of whose
    /// slots it holds already.
    fn full_limit(&self, entry: &Waiting, own: usize) -> Option<HeldBy> {
        let repository = entry.repository.as_ref();
        let in_repository = (repository).map_or(0, |id| self.used.get(id).copied().unwrap_or(0));
        full_limit(self.limits, repository, [self.total, in_repository], own)
    }

    /// Start the agent of `entry`, which takes the slots beyond its `own`,
    /// and whose start `displaces` running work as its bid says.
    fn start_agent(&mut self, entry: &Waiting, own: usize, displaces: bool) {
        if !matches!(entry.work, Work::OneShot { .. }) {
            if let Some(repository) = entry.repository.as_ref() {
                *self.used.entry(repository.clone()).or_default() += 1 - own;
            }
            self.total += 1 - own;
        }
        self.rooms.start((None, None), true);
        // Each healthy interval restarts one stopped agent or one-shot run.
        self.recovered &= !entry.work.waits_for_recovery();
        if displaces {
            self.admission.displacing.insert(entry.id.clone());
        }
        self.admission.admitted.push(entry.id.clone());
    }

    fn finish(mut self) -> Admission {
        let admitted = &self.admission.admitted;
        self.admission.grants = (self.limits.jobs_of_builds).grants(self.room_for_jobs(), admitted);
        self.admission.claimants = std::mem::take(&mut self.target.claimants);
        self.admission.agent_memory = (self.target.budget.is_some()).then_some(self.target.agent);
        self.admission.displaced = self.target.displaced();
        self.admission
    }
}

impl AdmissionPass<'_> {
    /// A job takes only memory free beside the running work, displacing
    /// none.
    fn room_for_jobs(&self) -> concurrency::Room {
        let kept = (self.target.kept_free_for_builds()).map(|kept| kept.max(0));
        let kept = kept.map(|kept| u64::try_from(kept).unwrap_or(u64::MAX));
        let free = kept
            .zip(self.rooms.measured_left())
            .map(|(kept, room)| kept.min(room));
        concurrency::Room {
            free,
            overcommitted: self.limits.budget.map_or(0, |budget| budget.deficit),
            booking: self.builds.booking,
            booked_band: self.builds.booked_band,
            behind_unestimated: self.builds.unestimated_waits,
        }
    }
}

/// The jobs, commands and seed builds waiting as one admission pass
/// weighs them, and the booking of the highest-ranked one that waits for
/// memory.
struct Builds<'a> {
    timeline: &'a Timeline,
    /// Whether one the pass weighed waits.
    waiting: bool,
    /// Whether one the pass weighed waits without an estimate.
    unestimated_waits: bool,
    /// When the highest-ranked one that waits for memory starts, once the
    /// pass weighed it.
    booking: Option<Booking>,
    /// Whether `machine.max_jobs` holds back a CI job beside another.
    gated_jobs: bool,
    /// Whether the booked build is a CI job, which takes one of those
    /// slots at its booking.
    booked_job: bool,
    /// The band of the booked build, which running builds of that band or
    /// above pass when they grow.
    booked_band: Option<Band>,
    /// The margins of the builds the pass started, which pool with the
    /// running builds' at a booking.
    started_margins: Vec<u64>,
}

/// A build as a booking weighs it: what it is expected to use and to take,
/// none while unknown, and whether it is a CI job, which takes a job slot.
#[derive(Debug, Clone, Copy)]
struct Build {
    memory: Option<u64>,
    runs_for: Option<Duration>,
    job: bool,
}

/// What weighing a build decided, where nothing holds it back: that it
/// starts, or that the pass leaves it out, as a stopped run while healthy
/// readings have not recovered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Weighed {
    Started,
    LeftOut,
}

/// How a build fits: how it passes a booking, whether it starts only by
/// displacing running work, and the bytes it may use where it fits beside
/// memory outside Shoal only as its margin gives way.
#[derive(Debug, Clone, Copy, Default)]
struct BuildFit {
    pass: Option<Pass>,
    displaces: bool,
    may_use: Option<u64>,
}

/// How a job the hub granted this machine fits beside memory outside
/// Shoal and in its claim of memory: the bytes it may use where its margin
/// gives way, or what holds it back.
type WonFit = Result<Option<u64>, Box<Held>>;

/// What holds back a build, and where its memory stands in the target set.
#[derive(Debug, Clone)]
struct Held {
    unfit: Unfit,
    target: InTarget,
}

/// Where the memory of a build held back for it stands in the target set.
#[derive(Debug, Clone, Copy, PartialEq)]
enum InTarget {
    /// It did not fit, with this much left beside the running work that
    /// keeps its memory.
    Short(i128),
    /// It took its memory, which the running work it displaced has yet to
    /// give back, with this much left beside it and the claims before it.
    Claimed(i128),
    /// No target set weighs memory, such as without memory readings.
    Unweighed,
    /// It does not fit beside memory outside Shoal, which no running
    /// build's end frees, so it books no start.
    Outside,
}

impl From<Unfit> for Box<Held> {
    fn from(unfit: Unfit) -> Self {
        Box::new(Held {
            unfit,
            target: InTarget::Unweighed,
        })
    }
}

impl<'a> Builds<'a> {
    fn new(timeline: &'a Timeline, gated_jobs: bool) -> Self {
        Self {
            timeline,
            waiting: false,
            unestimated_waits: false,
            booking: None,
            gated_jobs,
            booked_job: false,
            booked_band: None,
            started_margins: Vec::new(),
        }
    }

    /// What holds back `build`, or how it passes a booking: while its
    /// estimate is unknown, a build that ranks ahead of it and waits; any
    /// build ranked below one that waits without an estimate, so that one
    /// starts once room for it frees; and below a booked one, a build that
    /// neither ends before the booking nor fits beside it.
    fn fits(&self, build: Build) -> Result<Option<Pass>, Unfit> {
        if build.memory.is_none() && self.waiting {
            return Err(Some(HeldBy::Unestimated));
        }
        if self.unestimated_waits {
            return Err(Some(HeldBy::BehindUnestimated));
        }
        let (Some(booking), Some(memory)) = (self.booking, build.memory) else {
            return Ok(None);
        };
        match booking.passes(memory, build.runs_for) {
            Some(pass) if !self.takes_booked_slot(build, pass) => Ok(Some(pass)),
            _ => Err(Some(HeldBy::BehindBooking {
                booked: self.booked_at(booking),
                ends: (build.runs_for).map(|runs_for| self.timeline.at(runs_for)),
            })),
        }
    }

    /// Whether `build`, passing the booking as `pass` says, would still
    /// hold back the booked CI job at its booking: a job beside it under
    /// `machine.max_jobs` holds a slot, or the busy CPU a further job waits
    /// for, past the booking.
    fn takes_booked_slot(&self, build: Build, pass: Pass) -> bool {
        let beside = matches!(pass, Pass::Beside(_));
        beside && build.job && self.booked_job && self.gated_jobs
    }

    /// A build expected to use `memory`, none while unknown, which is a CI
    /// `job` or not, waits for `held`, which this returns, with its booking
    /// for the first that waits for memory with an estimate. A build counts
    /// as waiting only for memory, which every build takes, rather than a
    /// limit of its kind, such as `machine.max_jobs`.
    fn held(&mut self, (memory, job, band): (Option<u64>, bool, Band), held: Held) -> Unfit {
        let for_memory = matches!(
            held.unfit,
            Some(HeldBy::Memory { .. } | HeldBy::Unestimated)
        );
        if !for_memory || held.target == InTarget::Outside {
            return held.unfit;
        }
        self.waiting = true;
        self.unestimated_waits |= memory.is_none();
        match (held.unfit, memory, self.booking) {
            (Some(HeldBy::Memory { needed, left, .. }), Some(whole), None) => {
                self.booked_job = job;
                self.booked_band = Some(band);
                self.book((needed, whole), left, held.target)
            }
            (unfit, ..) => unfit,
        }
    }

    /// Book the start of the highest-ranked build that waits for memory,
    /// which needs more than `needed` where `left` is left, as `target`
    /// says where its memory stands, and say what holds it back. Its
    /// booking counts it `whole`, its margin as a whole too, since running
    /// builds that end by then leave a smaller pool.
    fn book(&mut self, (needed, whole): (u64, u64), left: u64, target: InTarget) -> Unfit {
        let free = match target {
            // Its start waits only for the memory displaced work gives back.
            InTarget::Claimed(beside) => {
                self.booking = Some(Booking::now(beside));
                return Some(HeldBy::Memory {
                    needed,
                    left,
                    whole_machine: false,
                });
            }
            InTarget::Short(free) => free,
            InTarget::Unweighed | InTarget::Outside => i128::from(left),
        };
        let booking = (self.timeline).booking_beside(whole, free, &self.started_margins);
        self.booking = Some(booking);
        let at = self.booked_at(booking);
        Some(HeldBy::Booked {
            needed,
            left,
            at,
            whole_machine: false,
        })
    }

    /// Leave less beside the booking once a build that passed it started.
    fn passed(&mut self, pass: Option<Pass>) {
        if let (Some(booking), Some(pass)) = (self.booking.as_mut(), pass) {
            booking.passed(pass);
        }
    }

    /// When `booking` starts its build, none while that is unknown.
    fn booked_at(&self, booking: Booking) -> Option<shoal_protocol::time::UnixTime> {
        match booking {
            Booking::At { after, .. } => Some(self.timeline.at(after)),
            Booking::Unknown => None,
        }
    }
}

/// `held` for a build that `capped` counts at all the machine's work may
/// use, which its estimate passes.
fn needs_whole_machine(held: HeldBy, capped: bool) -> HeldBy {
    if !capped {
        return held;
    }
    match held {
        HeldBy::Memory { needed, left, .. } => HeldBy::Memory {
            needed,
            left,
            whole_machine: true,
        },
        HeldBy::Booked {
            needed, left, at, ..
        } => HeldBy::Booked {
            needed,
            left,
            at,
            whole_machine: true,
        },
        held => held,
    }
}

/// What holds back the command or seed build `entry`, expected to use
/// `expected` bytes more, `footprint` in all, and to take `runs_for`, or an
/// agent's start while its estimate is unknown, or how it fits. Beside
/// memory outside Shoal it needs room for all it uses, since what a paused
/// command holds already counts as Shoal's work.
fn measured_fit(
    (builds, target, rooms): (&Builds, &mut Target, &Rooms),
    entry: &Waiting,
    (expected, footprint, runs_for): (Option<u64>, Option<capacity::Footprint>, Option<Duration>),
    (discount, claim): (u64, Option<Cost>),
) -> Result<BuildFit, Box<Held>> {
    let build = Build {
        memory: expected.map(|expected| expected + discount),
        runs_for,
        job: false,
    };
    let pass = builds.fits(build)?;
    let may_use = outside_fit(rooms, footprint)?;
    let needed = expected.unwrap_or(target.agent);
    let profile = target.profile(entry, needed, claim.as_ref());
    claimed(target, entry, claim)?;
    (rooms.fits_command(expected, &profile)).map_err(|unfit| target.held_after_claim(unfit))?;
    Ok(BuildFit {
        pass,
        displaces: false,
        may_use,
    })
}

/// What holds back the CI job `entry`, expected to use `cost`, beside
/// `running` jobs under `limits`, or how it fits. A job the hub granted
/// this machine is `won`, with how it fit before the pass beside memory
/// outside Shoal and in the claim of its memory: its claim counted it under
/// `machine.max_jobs` and the CPU rule already, and it waited its turn as
/// an offer, so only room holds it back. An offer's bid displaces nothing,
/// so one that fits only by displacing waits for no memory that only its
/// win frees.
fn job_fits(
    (builds, target, rooms): (&Builds, &mut Target, &Rooms),
    (limits, running): (&JobLimits, u32),
    (entry, cost): (&Waiting, capacity::JobCost),
    (won, discount, claim): (Option<WonFit>, u64, Option<Cost>),
) -> Result<BuildFit, Box<Held>> {
    let fit = match won {
        Some(fit) => BuildFit {
            may_use: fit?,
            ..BuildFit::default()
        },
        None => {
            let build = Build {
                memory: cost.memory().map(|memory| memory + discount),
                runs_for: cost.estimate.and_then(|estimate| estimate.runs_for()),
                job: true,
            };
            let pass = builds.fits(build)?;
            job_fit(limits, running)?;
            let may_use = outside_fit(rooms, job_footprint(&cost))?;
            let displaces = claim_job(target, entry, claim)?;
            BuildFit {
                pass,
                displaces,
                may_use,
            }
        }
    };
    let fits = match (entry.work, fit.displaces) {
        (Work::PooledJob { .. }, true) => rooms.fits_displacing_job_bid(),
        _ => rooms.fits_job(cost),
    };
    fits.map_err(|unfit| target.held_after_claim(unfit))?;
    Ok(fit)
}

/// `cost` counted at what its margin adds to the running builds' margins,
/// pooled into `pool`, rather than at the whole of it.
fn pooled_cost(cost: capacity::JobCost, pool: u64) -> capacity::JobCost {
    let estimate = (cost.estimate).map(|estimate| {
        let margin = estimate.margin.map_or(0, |margin| margin.memory);
        let added = capacity::added_to_pool(pool, margin);
        shoal_protocol::runs::Estimate {
            memory: estimate.memory.saturating_sub(margin) + added,
            margin: (estimate.margin).map(|margin| shoal_protocol::runs::Margin {
                memory: added,
                ..margin
            }),
            ..estimate
        }
    });
    capacity::JobCost { estimate, ..cost }
}

/// What a CI job expected to use `cost` needs beside memory outside Shoal,
/// none while its estimate is unknown.
fn job_footprint(cost: &capacity::JobCost) -> Option<capacity::Footprint> {
    cost.estimate.as_ref().map(capacity::Footprint::of)
}

/// What holds back a build of `footprint`, where it is known, beside
/// memory outside Shoal, or the bytes it may use there where its margin
/// gives way.
fn outside_fit(
    rooms: &Rooms,
    footprint: Option<capacity::Footprint>,
) -> Result<Option<u64>, Box<Held>> {
    (rooms.fits_beside_outside(footprint)).map_err(|unfit| Box::new(outside_held(unfit)))
}

/// How the job `won` fits beside memory outside Shoal in the `measured`
/// room: the bytes it may use where its margin gives way, or what holds it
/// back. A start needs nothing there.
fn won_beside_outside(measured: &capacity::Room, won: &Won) -> WonFit {
    let footprint = won.job.as_ref().and_then(job_footprint);
    (measured.fits_beside_outside(footprint)).map_err(|unfit| Box::new(outside_held(unfit)))
}

/// A build held back by `unfit` beside memory outside Shoal.
fn outside_held(unfit: Unfit) -> Held {
    Held {
        unfit,
        target: InTarget::Outside,
    }
}

/// What holds back an agent's start in `rooms`. A pooled start's bid that
/// `displaces` running work waits for no memory that only its win frees.
fn agent_fits(rooms: &Rooms, displaces: bool) -> Result<(), Unfit> {
    match displaces {
        true => rooms.fits_agent_without_more_memory(),
        false => rooms.fits_agent(),
    }
}

/// Take the memory of the CI job `entry`, expected to use `cost`, from the
/// target set, returning whether it starts only by displacing running
/// work, or what holds it back.
fn claim_job(target: &mut Target, entry: &Waiting, claim: Option<Cost>) -> Result<bool, Box<Held>> {
    match entry.work {
        Work::PooledJob { .. } => {
            (target.bid(entry, claim)).map_err(|held| target.held_short(held))
        }
        _ => claimed(target, entry, claim).map(|()| false),
    }
}

/// What holds back `entry` from `target`'s claim of `memory`, or else an
/// agent's start, with what the target set leaves free beside the running
/// work that keeps its memory.
fn claimed(target: &mut Target, entry: &Waiting, claim: Option<Cost>) -> Result<(), Box<Held>> {
    match target.claim(entry, claim) {
        Some(held) => Err(target.held_short(held)),
        None => Ok(()),
    }
}

/// Whether the won claim of `cost` for the pooled work `entry` would
/// displace running work, as [`Budget::claim_displaces`] answers it, a
/// build's claim drawing first on the bytes only builds may claim.
fn displaces_for(budget: &Budget, entry: &Waiting, cost: Cost, first: bool) -> Result<bool, u64> {
    let (claim, runs_for) = ((entry.band, cost), entry.work.runs_for());
    match entry.work.is_build() {
        true => budget.claim_build_displaces(claim, runs_for, first),
        false => budget.claim_displaces(claim, runs_for, first),
    }
}

/// Take `cost` for the bid of pooled `work` as [`Budget::claim_free`]
/// does, a build's bid drawing first on the bytes only builds may claim.
fn claim_free_for(budget: &mut Budget, work: Work, cost: Cost) {
    match work.is_build() {
        true => budget.claim_build_free(cost),
        false => {
            budget.claim_free(cost);
        }
    }
}

/// Take `cost` for the work `entry` from `budget` as
/// [`Budget::claim_guarded`] does, a build's claim drawing first on the
/// bytes only builds may claim.
fn claim_for(budget: &mut Budget, work: Option<Work>, band: Band, cost: Cost) -> Result<(), u64> {
    let runs_for = work.and_then(Work::runs_for);
    match work.is_some_and(Work::is_build) {
        true => budget.claim_build_guarded(band, cost, runs_for),
        false => budget.claim_guarded(band, cost, runs_for),
    }
}

/// The target set's budget as one admission pass fills it, while measured
/// memory leaves a number of bytes free.
struct Target {
    budget: Option<Budget>,
    /// What an agent's start is expected to use.
    agent: u64,
    /// What each waiting command or seed build whose key's runs predict it
    /// is expected to hold in each step from its start.
    profiles: HashMap<QueueEntryId, Profile>,
    /// Whether a job, command or seed build that does not fit takes all
    /// that is left, as the first one starts whatever its estimate while no
    /// job, command or seed build runs.
    first_measured: bool,
    /// Whether an agent's start that does not fit takes all that is left,
    /// as an idle machine admits one agent whatever its memory.
    first_agent: bool,
    /// The entries whose claims the budget granted, with their bands.
    claimants: Vec<(QueueEntryId, Band)>,
}

impl Target {
    fn new(limits: &Limits) -> Self {
        let idle = |room: &capacity::Room| matches!(room, capacity::Room::Idle { .. });
        let budget = limits.budget.map(|budget| {
            let room = BudgetRoom {
                free: budget.free,
                deficit: budget.deficit,
                relief: limits.relief.clone(),
                allowance: limits.allowance,
                builds_only: budget.builds_only,
            };
            let givers = limits.givers.clone();
            (
                Budget::new(&room, givers).pooled(limits.margin_pool),
                budget.agent,
            )
        });
        Self {
            agent: budget.as_ref().map_or(0, |(_, agent)| *agent),
            profiles: limits.profiles.clone(),
            budget: budget.map(|(budget, _)| budget),
            first_measured: idle(&limits.measured),
            first_agent: idle(&limits.room),
            claimants: Vec::new(),
        }
    }

    /// Take what `entry` is expected to use, `memory` or else an agent's
    /// start, returning what holds it back when it falls outside the
    /// target set.
    fn claim(&mut self, entry: &Waiting, cost: Option<Cost>) -> Option<HeldBy> {
        let cost = self.over_time(entry, cost);
        let first = self.first(entry.work);
        let budget = self.budget.as_mut()?;
        let runs_for = entry.work.runs_for();
        let needed = budget.needs_beside(entry.band, cost.clone(), runs_for);
        let claimed = claim_for(budget, Some(entry.work), entry.band, cost);
        // A start that takes memory, or the exception, uses up the exceptions
        // of an idle machine; one that does neither leaves them to the next.
        // Either is a claimant.
        if claimed.is_ok() || first {
            self.use_up_exceptions(entry.work);
            self.claimants.push((entry.id.clone(), entry.band));
        }
        let left = claimed.err()?;
        if first {
            self.budget.as_mut()?.claim_all(entry.band);
            return None;
        }
        Some(HeldBy::Memory {
            needed,
            left,
            whole_machine: false,
        })
    }

    /// What `entry` claims, `cost` or else an agent's start, its central
    /// part held in each step as its key's runs predict, where they do, and
    /// no step above what it claims as one number.
    fn over_time(&self, entry: &Waiting, cost: Option<Cost>) -> Cost {
        let cost = cost.unwrap_or(Cost::from(self.agent));
        match self.profiles.get(&entry.id) {
            Some(profile) => Cost {
                central: profile.capped(cost.central.highest()),
                ..cost
            },
            None => cost,
        }
    }

    /// What `entry`, counted at `needed`, is expected to hold in each step
    /// from its start: where its key's runs predict a profile, that profile
    /// up to its `claim`'s central part, plus the rest of `needed`, its
    /// margin, in every step, and `needed` throughout otherwise.
    fn profile(&self, entry: &Waiting, needed: u64, claim: Option<&Cost>) -> Profile {
        match self.profiles.get(&entry.id) {
            Some(profile) => {
                let central = claim.map_or(needed, |claim| claim.central.highest().min(needed));
                (profile.capped(central)).plus(&Profile::flat(needed - central))
            }
            None => Profile::flat(needed),
        }
    }

    /// Whether `work` that does not fit takes all that is left, as the
    /// first of its kind on an idle machine does.
    fn first(&self, work: Work) -> bool {
        match work.is_build() {
            true => self.first_measured,
            false => self.first_agent,
        }
    }

    /// Use up the exceptions of an idle machine for a start of `work`. Only
    /// a job, command or seed build uses up their own, which holds while
    /// none of them runs, beside agents too.
    fn use_up_exceptions(&mut self, work: Work) {
        self.first_agent = false;
        if work.is_build() {
            self.first_measured = false;
        }
    }

    /// Take what the pooled start or CI job `entry` bids for is expected to
    /// use, `memory` or else an agent's start, from what no running work
    /// holds, so the bid displaces nothing. Returns whether the task's
    /// claim once won would displace running work, or what holds it back
    /// where even that leaves no room.
    fn bid(&mut self, entry: &Waiting, cost: Option<Cost>) -> Result<bool, HeldBy> {
        let (cost, first) = (self.over_time(entry, cost), self.first(entry.work));
        let Some(budget) = self.budget.as_mut() else {
            return Ok(false);
        };
        let needed = budget.needs_beside(entry.band, cost.clone(), entry.work.runs_for());
        let displaces =
            displaces_for(budget, entry, cost.clone(), first).map_err(|left| HeldBy::Memory {
                needed,
                left,
                whole_machine: false,
            })?;
        claim_free_for(budget, entry.work, cost);
        self.use_up_exceptions(entry.work);
        Ok(displaces)
    }

    /// Take what the pooled start or CI job `won` the hub granted this
    /// machine is expected to use, in its band: the running work below its
    /// band that it needs falls out. One that does not fit even so takes
    /// all that is left, and returns what holds it back, unless it is a job
    /// the idle machine's exception lets through, as its bid did. A job
    /// uses up the idle machine's exceptions, as any job's claim does.
    fn claim_won(&mut self, won: &Won) -> Result<(), HeldBy> {
        let work = won.job.map(|cost| Work::Job { cost });
        let cost = (work.and_then(Work::claim_cost)).unwrap_or(Cost::from(self.agent));
        let runs_for = work.and_then(Work::runs_for);
        let first = work.is_some_and(|work| self.first(work));
        let Some(budget) = self.budget.as_mut() else {
            return Ok(());
        };
        let needed = budget.needs_beside(won.band, cost.clone(), runs_for);
        let claimed = claim_for(budget, work, won.band, cost).map_err(|left| {
            budget.guard(runs_for);
            budget.claim_all(won.band);
            HeldBy::Memory {
                needed,
                left,
                whole_machine: false,
            }
        });
        self.claimants.push((won.id.clone(), won.band));
        if let Some(work) = work {
            self.use_up_exceptions(work);
        }
        match claimed {
            Err(_) if first => Ok(()),
            claimed => claimed,
        }
    }

    /// What the budget leaves a build beside the running work that keeps
    /// its memory, the bytes only builds may claim included, none without
    /// one.
    fn kept_free_for_builds(&self) -> Option<i128> {
        (self.budget.as_ref()).map(|budget| budget.kept_free() + i128::from(budget.builds_only()))
    }

    /// What holds back a build the budget, if any, found no room for, as
    /// `held` says, with what it leaves free beside the running work that
    /// keeps its memory.
    fn held_short(&self, held: HeldBy) -> Box<Held> {
        Box::new(Held {
            unfit: Some(held),
            target: (self.kept_free_for_builds()).map_or(InTarget::Unweighed, InTarget::Short),
        })
    }

    /// What holds back a build that the budget, if any, let take its
    /// memory, where the room now free does not fit it for `unfit`.
    fn held_after_claim(&self, unfit: Unfit) -> Box<Held> {
        let target = match &self.budget {
            Some(budget) => InTarget::Claimed(budget.left_beside_claims()),
            None => InTarget::Unweighed,
        };
        Box::new(Held { unfit, target })
    }

    fn displaced(self) -> Vec<Giver> {
        self.budget.map(Budget::displaced).unwrap_or_default()
    }
}

/// Why `limits` never admit a heavy agent's start of `work`. Only a launch
/// has a failed state to turn to, and one that starts at once never waits
/// for the limits.
fn never_admits(limits: &Limits, work: Work) -> Option<Unadmittable> {
    let none = work == Work::Launch { at_once: false } && limits.global == Some(0);
    none.then_some(Unadmittable::NoHeavyAgents)
}

/// Whether a job's start beside `running` jobs fits before memory: the
/// count of `machine.max_jobs`, or else under `dynamic` the busy CPU.
fn job_fit(limits: &JobLimits, running: u32) -> Result<(), Unfit> {
    if limits.fixed.is_some_and(|limit| running >= limit) {
        return Err(Some(HeldBy::MaxJobs));
    }
    let Some(cpu) = limits.cpu else {
        return Ok(());
    };
    // The CPU reading predates the pass's starts, so it shows nothing of a
    // job the pass started.
    if running > limits.running {
        return Err(None);
    }
    cpu.fits_job(running).map_err(Some)
}

/// The count an agent's start in `repository` would exceed. `own` of the
/// repository's `used` slots are the entry's own already. A chat without a
/// repository meets the machine's limit alone.
fn full_limit(
    limits: &Limits,
    repository: Option<&RepositoryId>,
    [total, used]: [usize; 2],
    own: usize,
) -> Option<HeldBy> {
    let full = |count: usize, limit: Option<u32>| {
        limit.is_some_and(|limit| count.saturating_sub(own) >= limit as usize)
    };
    if full(total, limits.global) {
        Some(HeldBy::MaxHeavyAgents)
    } else if full(used, repository.and_then(|id| limits.repository(id))) {
        Some(HeldBy::RepositoryLimit)
    } else {
        None
    }
}

/// Whether `limits` admit some job beside the `occupied` slots: one that
/// needs no more than whatever room is left, since a waiting job's cost may
/// be that small.
pub fn room_for_a_job(occupied: &[Option<RepositoryId>], limits: &Limits) -> bool {
    let probe = [Waiting {
        id: QueueEntryId::from(String::new()),
        repository: Some(String::new().into()),
        work: Work::Job {
            cost: capacity::JobCost::counted_at(0),
        },
        light: false,
        band: Band::Unranked,
    }];
    !admit(occupied, &probe, limits, false).admitted.is_empty()
}

/// What the admitted one-shot run `oneshot` does to measured memory: a
/// review's agent counts as an agent's start, a command or seed build at
/// what it has yet to use of its expected memory.
fn oneshot_activity(oneshot: AdmittedOneShot) -> Activity {
    if oneshot.paused {
        return Activity::Paused;
    }
    match oneshot.work {
        OneShotWork::Review => Activity::Running {
            age: oneshot.running_for,
            memory: None,
        },
        OneShotWork::Measured(_) => Activity::Measured {
            expected: oneshot.expected,
            margin: oneshot.margin,
            using: oneshot.using,
        },
    }
}

/// A repository's configured value as a slot count. Memory admission
/// measures the whole machine, so a repository's `dynamic` adds no limit of
/// its own.
fn repository_limit(limit: RunLimit) -> Option<u32> {
    match limit {
        RunLimit::Fixed(value) => Some(value.get()),
        RunLimit::Dynamic | RunLimit::Unlimited => None,
    }
}

impl Agents {
    /// The limits given the agents' `slots` and the `jobs` in use, with each
    /// named repository's. A repository without its own value inherits the
    /// global one, which the machine limit already covers.
    pub async fn agent_limits(
        &self,
        daemon: &dyn Daemon,
        repositories: Vec<RepositoryId>,
        slots: &[Slot],
        jobs: &[Activity],
    ) -> Result<Limits> {
        let (_, limits) = (self.measured_limits(daemon, repositories, slots, jobs)).await?;
        Ok(limits)
    }

    /// The reading [`Agents::agent_limits`] measures with the limits it
    /// gives, so what reads both goes by one reading.
    pub async fn measured_limits(
        &self,
        daemon: &dyn Daemon,
        repositories: Vec<RepositoryId>,
        slots: &[Slot],
        jobs: &[Activity],
    ) -> Result<(capacity::HostSample, Limits)> {
        let config = self.config.current();
        let overload = &config.machine.overload;
        let activities = self.activities(slots, jobs);
        let (measured, cap, activities) = self.measure(daemon, overload, activities).await?;
        let sample = measured.sample;
        let counted = || capacity::Agents::count(activities.iter().copied());
        self.agent_queue.keep_counting(Counting {
            cap,
            unestimated: counted().agent_memory(),
        });
        let room = capacity::room(&sample, counted(), overload);
        let max_jobs = config.machine.max_jobs;
        let mut limits = Limits {
            global: config.machine.max_heavy_agents.fixed(),
            jobs: JobLimits {
                running: jobs.len().try_into().unwrap_or(u32::MAX),
                fixed: max_jobs.fixed(),
                cpu: (max_jobs == MachineLimit::Dynamic).then(|| self.job_cpu(overload)),
            },
            budget: capacity::budget(&sample, counted(), overload),
            allowance: planned_overrun(&config.machine, measured.swap, sample.lent.bytes),
            relief: self.agent_queue.relief(cap),
            paced: overload.memory.enabled,
            cap,
            margin_pool: counted().margin_reserve,
            held_machine: capacity::machine_hold(&sample, &measured.memory, overload),
            ..Limits::new(room, capacity::measured_room(&sample, counted(), overload))
        };
        for id in repositories {
            if limits.repositories.contains_key(&id) {
                continue;
            }
            let layers = daemon.settings().repository_layers(&id).await?;
            let resolved = config.resolve(&layers)?;
            limits
                .repositories
                .insert(id, repository_limit(resolved.agents.max_heavy_running));
        }
        Ok((sample, limits))
    }

    /// Whether some CI job could start now beside the agents and jobs in
    /// use; the forge's waiting jobs are read only then.
    pub async fn job_could_start(&self, daemon: &dyn Daemon) -> Result<bool> {
        let any_runner = self.records.jobs().runners_registered(&self.store.state());
        if !any_runner {
            return Ok(false);
        }
        let light = self.light(daemon).await?;
        let slots = self.occupied_slots(daemon, &HashSet::new(), &light).await;
        let held = self.held_jobs().await?;
        let jobs = self.job_activities(daemon, &held).await?;
        let limits = self
            .agent_limits(daemon, Vec::new(), &slots, &jobs.activities)
            .await?;
        let occupied: Vec<_> = slots.into_iter().map(|slot| slot.repository).collect();
        Ok(room_for_a_job(&occupied, &limits))
    }

    /// What the agents' `slots`, the `jobs` and the admitted one-shot runs
    /// do to measured memory.
    fn activities(&self, slots: &[Slot], jobs: &[Activity]) -> Vec<Activity> {
        // A one-shot run holds no slot, but uses the machine's memory.
        (slots.iter())
            .map(|slot| slot.activity)
            .chain(jobs.iter().copied())
            .chain(
                self.agent_queue
                    .admitted_oneshots()
                    .into_iter()
                    .map(oneshot_activity),
            )
            .collect()
    }

    /// A reading of the machine's memory and disk, the cap it sets on
    /// what admission counts a build at, and `activities` as it counts
    /// them under that cap.
    async fn measure(
        &self,
        daemon: &dyn Daemon,
        overload: &Overload,
        activities: Vec<Activity>,
    ) -> Result<(Measured, MachineCap, Vec<Activity>)> {
        let paths = self.admission_paths(daemon).await?;
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let memory =
            capacity::read_memory(overload, daemon.memory(), self.agent_queue.paused_swap());
        let cap = memory.cap(overload);
        let activities: Vec<_> = (activities.into_iter())
            .map(|activity| cap.activity(activity))
            .collect();
        let counted = capacity::Agents::count(activities.iter().copied());
        let swap = SwapCover {
            free: daemon.memory().disk_swap_free(),
            reserved: Reserved::of(&counted),
        };
        let machine = &self.config.current().machine;
        let reserve = capacity::Reserve {
            covered: covered_reserve(machine, swap),
            lent: capacity::Lent {
                bytes: lent_to_builds(machine, swap),
                to_new_builds: self.job_cpu(overload).has_idle_cores(),
            },
            outside: outside_memory::margin(&self.store.state(), UnixTime::now()),
        };
        let sample = capacity::sample(&paths, overload, (&memory, reserve), &self.free_space);
        let measured = Measured {
            sample,
            memory,
            swap,
        };
        Ok((measured, cap, activities))
    }

    pub(super) fn reserve_swap(&self, daemon: &dyn Daemon) -> u64 {
        let swap_free = daemon.memory().disk_swap_free();
        reserve_swap(&self.config.current().machine, swap_free)
    }

    /// The machine's busy CPU over the CPU warning's window, against the level
    /// at which a job beside running ones waits. None once the overload
    /// monitor's sampling pauses.
    fn job_cpu(&self, overload: &Overload) -> capacity::Cpu {
        let window = Duration::from_secs(overload.warning.cpu_sustained_seconds);
        let gap = crate::overload::sample_gap(overload);
        capacity::Cpu {
            busy: (self.busy_cpu).percent(tokio::time::Instant::now(), window, gap),
            level: overload.warning.cpu_used_percent,
        }
    }

    /// Whether free disk space holds back new starts, as it holds back an
    /// agent's beside running work: below the warning threshold, with disk
    /// protection on.
    pub async fn disk_holds_back_starts(&self, daemon: &dyn Daemon) -> Result<bool> {
        let config = self.config.current();
        let paths = self.admission_paths(daemon).await?;
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let overload = &config.machine.overload;
        Ok(capacity::disk_low(
            self.free_space.least(&paths, overload).as_ref(),
            overload,
        ))
    }

    /// The paths whose free space admission reads: daemon state first, then
    /// every workspace, then each repository's directory of workspaces, which
    /// also holds its seed and the workspaces it has none of yet.
    async fn admission_paths(&self, daemon: &dyn Daemon) -> Result<Vec<PathBuf>> {
        let repositories = daemon.repositories().list().await?;
        Ok(std::iter::once(self.paths.state.clone())
            .chain(daemon.spaces().workspace_paths().await?)
            .chain(repositories.into_iter().map(|repo| repo.workspaces_dir))
            .collect())
    }
}

mod rooms;

/// Whether `work`, which the hub `won` for this machine, starts in the
/// slot its claim holds, its memory claimed already: a pooled start's
/// launch, or the launch or restore an import of a space handed over
/// queued.
fn starts_in_won_slot(work: Work, won: bool) -> bool {
    won && matches!(work, Work::Launch { .. } | Work::Restore { .. })
}

/// The free swap on disk, of `swap_free` bytes, that may hold the reserve
/// for mispredictions under `machine`: none where `load` keeps the reserve
/// in RAM.
pub(crate) fn reserve_swap(machine: &config::machine::Machine, swap_free: u64) -> u64 {
    match machine.swap_covers_reserve() {
        true => swap_free,
        false => 0,
    }
}

/// What the running jobs, commands and seed builds reserve beyond what
/// they hold: their margins, pooled, and what they have yet to use of
/// their central predictions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Reserved {
    pub margins: u64,
    pub central: u64,
}

impl Reserved {
    pub(crate) fn of(counted: &capacity::Agents) -> Self {
        Self {
            margins: counted.margin_reserve,
            central: counted.central_reservation(),
        }
    }
}

/// What free swap on disk may hold of the running work's reservations:
/// `free` bytes of it and the work's `reserved` bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SwapCover {
    pub free: u64,
    pub reserved: Reserved,
}

/// The bytes of the running work's pooled margins that free swap on disk
/// holds under `machine`, which the machine's RAM then leaves for new
/// work.
pub(crate) fn covered_reserve(machine: &config::machine::Machine, swap: SwapCover) -> u64 {
    (swap.reserved.margins).min(reserve_swap(machine, swap.free))
}

/// The bytes of what the running builds have yet to use of their central
/// predictions that free swap on disk holds under a load that plans
/// overruns: up to what the overrun margin leaves once swap holds the
/// margins.
pub(crate) fn lent_to_builds(machine: &config::machine::Machine, swap: SwapCover) -> u64 {
    let margin = machine.planned_overrun(swap.free).bytes;
    (swap.reserved.central).min(margin.saturating_sub(covered_reserve(machine, swap)))
}

/// How far admission may plan the work's memory past the warning
/// threshold under `machine`, and for how long: what the overrun margin
/// leaves once swap holds the margins and the `lent` bytes of the room.
pub(crate) fn planned_overrun(
    machine: &config::machine::Machine,
    swap: SwapCover,
    lent: u64,
) -> Overrun {
    let margin = machine.planned_overrun(swap.free);
    let held = covered_reserve(machine, swap).saturating_add(lent);
    Overrun::of(margin.bytes.saturating_sub(held), margin.lasts)
}
#[cfg(test)]
mod tests;
