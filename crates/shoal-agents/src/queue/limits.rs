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
    pooled::ClaimedWork,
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

/// A build fits what measured memory and disk leave, and an agent waits only
/// for readings that hold every start; a number caps the count on top of that.
#[derive(Debug)]
pub struct Limits {
    pub global: Option<u32>,
    pub room: capacity::AgentRoom,
    pub measured: capacity::Room,
    pub repositories: HashMap<RepositoryId, Option<u32>>,
    pub jobs: JobLimits,
    pub givers: Vec<Giver>,
    pub budget: Option<capacity::Budget>,
    pub relief: Profile,
    pub allowance: Overrun,
    pub profiles: HashMap<QueueEntryId, Profile>,
    pub won: Vec<Won>,
    /// A paced pass waits for the next reading after a start. Otherwise each
    /// start takes its share of the rooms, and the rest of the pass fills what
    /// is left.
    pub paced: bool,
    pub timeline: Timeline,
    pub cap: MachineCap,
    /// Pooled as [`capacity::pooled_margin`] says. A waiting build's margin
    /// joins them.
    pub margin_pool: u64,
    pub held_machine: Option<HoldCause>,
    pub jobs_of_builds: JobsOfBuilds,
    pub settled_agents: Option<u64>,
}

struct Measured {
    sample: capacity::HostSample,
    memory: capacity::MemoryRead,
    swap: SwapCover,
}

/// One whose launch or job waits among the entries goes by that entry's ID,
/// which then claims nothing more.
#[derive(Debug, Clone, PartialEq)]
pub struct Won {
    pub id: QueueEntryId,
    pub band: Band,
    pub job: Option<capacity::JobCost>,
}

#[derive(Debug, Default)]
pub struct JobLimits {
    pub running: u32,
    pub fixed: Option<u32>,
    pub cpu: Option<capacity::Cpu>,
}

impl JobLimits {
    /// A number caps their count, and `dynamic` holds a further one for the
    /// busy CPU.
    fn gates_jobs_beside(&self) -> bool {
        self.fixed.is_some() || self.cpu.is_some()
    }
}

impl Limits {
    pub fn new(room: capacity::AgentRoom, measured: capacity::Room) -> Self {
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
            settled_agents: None,
        }
    }

    fn repository(&self, id: &RepositoryId) -> Option<u32> {
        self.repositories.get(id).copied().flatten()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Work {
    /// One whose start asked to start it `at_once` waits only until its setup
    /// lets it, when that start takes it past the limits.
    Launch {
        at_once: bool,
    },
    Job {
        cost: capacity::JobCost,
    },
    OneShot {
        after_stop: bool,
    },
    /// `footprint` is all it uses once it runs, which a paused command's
    /// `expected` leaves what it holds out of.
    Measured {
        expected: Option<u64>,
        footprint: Option<capacity::Footprint>,
        runs_for: Option<Duration>,
        after_stop: bool,
    },
    /// `holds_slot` says its agent keeps its slot while it waits, as one whose
    /// wrapper waits for healthy readings does.
    Restore {
        holds_slot: bool,
        wake: Wake,
    },
    /// Weighed as a heavy launch, holding a slot while the machine bids.
    Pooled,
    /// It bids only where the job fits in memory no running work holds, so its
    /// win displaces nothing.
    PooledJob {
        cost: capacity::JobCost,
    },
}

impl Work {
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

    fn is_build(self) -> bool {
        matches!(
            self,
            Work::Measured { .. } | Work::Job { .. } | Work::PooledJob { .. }
        )
    }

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// Sustained healthy readings, for an agent load or disk space stopped
    /// mid-turn, or one the OOM killer ended once any update it waits for came.
    /// `keeps_slot` says its waiting wrapper keeps the agent's slot, as after a
    /// stop mid-turn.
    Recovery { keeps_slot: bool },
    /// For an agent stopped between turns, which holds no slot meanwhile; `due`
    /// once one waits.
    Update { due: bool },
    /// For a restore `shoal resume` asked for or an agent stopped mid-turn
    /// otherwise, which holds no slot meanwhile.
    Slot,
}

impl Wake {
    /// The grant keeps the recovery `epoch` its healthy readings used up, when
    /// it needs them.
    pub fn grant(self, epoch: Option<u64>) -> Option<Grant> {
        match self {
            Wake::Recovery { .. } => epoch.map(Grant::Recovery),
            Wake::Update { .. } => Some(Grant::Update),
            Wake::Slot => Some(Grant::Queue),
        }
    }

    pub fn has_come(self, recovered: bool) -> bool {
        match self {
            Wake::Recovery { .. } => recovered,
            Wake::Update { due } => due,
            Wake::Slot => true,
        }
    }
}

#[derive(Clone)]
pub struct Waiting {
    pub id: QueueEntryId,
    pub repository: Option<RepositoryId>,
    pub work: Work,
    pub light: bool,
    pub band: Band,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unadmittable {
    NoHeavyAgents,
}

impl Unadmittable {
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Assumed {
    pub build: Option<u64>,
    pub agent: Option<u64>,
}

#[derive(Debug, Default)]
pub struct Admission {
    pub admitted: Vec<QueueEntryId>,
    pub pooled: HashMap<QueueEntryId, ClaimedWork>,
    pub displaced: Vec<Giver>,
    pub claimants: Vec<(QueueEntryId, Band)>,
    pub won: Vec<QueueEntryId>,
    pub held: HashMap<QueueEntryId, HeldBy>,
    pub unadmittable: Vec<(QueueEntryId, Unadmittable)>,
    pub assumed: Assumed,
    pub held_machine: Option<HoldCause>,
    /// Predicted to end before the booking they passed: a command among them
    /// gives way to the booked build once it runs past that.
    pub backfilled: Vec<QueueEntryId>,
    /// An idle machine starts them only as their margins give way to memory
    /// outside Shoal. The bytes are all each may use.
    pub margin_given_way: HashMap<QueueEntryId, u64>,
    pub grants: concurrency::Grants,
}

impl Admission {
    fn admit_build(&mut self, entry: &Waiting, fit: &BuildFit) {
        if fit.pass == Some(Pass::EndsFirst) {
            self.backfilled.push(entry.id.clone());
        }
        if let Some(may_use) = fit.may_use {
            self.margin_given_way.insert(entry.id.clone(), may_use);
        }
        self.admit(entry);
    }

    fn admit(&mut self, entry: &Waiting) {
        self.start(&entry.id, entry.work, entry.light);
    }

    /// Admits `work`, with what its bid reserves where the pool offers it.
    pub(super) fn start(&mut self, id: &QueueEntryId, work: Work, light: bool) {
        self.admitted.push(id.clone());
        let claim = match work {
            Work::Pooled if light => ClaimedWork::LightStart,
            Work::Pooled => ClaimedWork::Start,
            Work::PooledJob { cost } => {
                // The pass has already pooled this margin. A pending bid
                // reserves those bytes without pooling them a second time.
                let memory = self.margin_given_way.get(id).copied().or(cost.memory());
                ClaimedWork::Job(
                    memory
                        .map(capacity::JobCost::counted_at)
                        .unwrap_or_default(),
                )
            }
            _ => return,
        };
        self.pooled.insert(id.clone(), claim);
    }

    fn hold(&mut self, entry: &Waiting, held: Option<HeldBy>) {
        if let Some(held) = held {
            self.held.insert(entry.id.clone(), held);
        }
    }
}

/// `occupied` holds one repository ID per used slot, `None` for a chat without
/// one. `docs/design/queue.md` gives the rules each kind of entry meets.
pub fn admit(
    occupied: &[Option<RepositoryId>],
    waiting: &[Waiting],
    limits: &Limits,
    recovered: bool,
) -> Admission {
    let mut pass = AdmissionPass::new(occupied, limits, recovered);
    for turn in turns(waiting, &limits.won) {
        match turn {
            Turn::Entry(entry) if entry.work.is_build() => pass.admit_build(entry),
            Turn::Entry(entry) => pass.admit_agent(entry),
            Turn::Reserve(won, cost) => pass.reserve_won(won, cost),
        }
    }
    pass.finish()
}

enum Turn<'a> {
    Entry(&'a Waiting),
    Reserve(&'a Won, capacity::JobCost),
}

impl Turn<'_> {
    fn is_build_below(&self, band: Band) -> bool {
        match self {
            Turn::Entry(entry) => entry.work.is_build() && entry.band < band,
            Turn::Reserve(..) => false,
        }
    }
}

/// The agents' starts the hub granted go first, since their claims hold their
/// slots already. A won CI job goes at its entry's place, so it takes no memory
/// ahead of work that ranks above it; one whose entry admission cannot start yet
/// goes ahead of the first entry of a lower band. One just granted has no entry
/// to rank it yet, so it keeps the room its bid held from every entry.
fn turns<'a>(waiting: &'a [Waiting], won: &'a [Won]) -> Vec<Turn<'a>> {
    let granted =
        |entry: &&Waiting| !entry.work.is_build() && won.iter().any(|won| won.id == entry.id);
    let (starts, rest): (Vec<&Waiting>, Vec<&Waiting>) = waiting.iter().partition(granted);
    let mut turns: Vec<Turn<'a>> = (starts.into_iter().chain(rest)).map(Turn::Entry).collect();
    for won in won {
        let entered = waiting.iter().any(|entry| entry.id == won.id);
        if let Some(cost) = won.job.filter(|_| !entered) {
            let after = |turn: &Turn| won.band == Band::Unranked || turn.is_build_below(won.band);
            let at = turns.iter().position(after).unwrap_or(turns.len());
            turns.insert(at, Turn::Reserve(won, cost));
        }
    }
    turns
}

struct AdmissionPass<'a> {
    limits: &'a Limits,
    total: usize,
    used: HashMap<RepositoryId, usize>,
    jobs: u32,
    rooms: Rooms,
    target: Target,
    builds: Builds<'a>,
    margin_pool: u64,
    recovered: bool,
    admission: Admission,
}

impl<'a> AdmissionPass<'a> {
    fn new(occupied: &[Option<RepositoryId>], limits: &'a Limits, recovered: bool) -> Self {
        let mut used: HashMap<RepositoryId, usize> = HashMap::new();
        for repository in occupied.iter().flatten() {
            *used.entry(repository.clone()).or_default() += 1;
        }
        let admission = Admission {
            won: limits.won.iter().map(|won| won.id.clone()).collect(),
            ..Admission::default()
        };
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
            target: Target::new(limits),
            builds: Builds::new(&limits.timeline, limits.jobs.gates_jobs_beside()),
            margin_pool: limits.margin_pool,
            recovered,
            admission,
        }
    }

    /// One that does not fit takes nothing, but for the idle machine's exception,
    /// which its bid took: its entry waits at its place once admission may start it.
    fn reserve_won(&mut self, won: &Won, cost: capacity::JobCost) {
        let cost = self.limits.cap.cost(cost);
        let work = Work::Job { cost };
        let entry = Waiting {
            id: won.id.clone(),
            repository: None,
            work,
            light: false,
            band: won.band,
        };
        // Check outside memory before the claim, which could displace
        // running work for a job that cannot start.
        let beside_outside = outside_fit(&self.rooms, job_footprint(&cost));
        if beside_outside.is_ok() {
            // What holds it back shows once its entry is weighed.
            let _held = self.target.claim(&entry, work.claim_cost());
        }
    }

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
            Err(unfit) => {
                let held = (unfit.reported()).map(|held| needs_whole_machine(held, capped));
                self.admission.hold(entry, held);
            }
        }
    }

    /// A booking counts the build's margin whole, since the pool may have
    /// shrunk by then.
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
        // A won job's claim holds its slot already.
        let takes_slot = slotted && !self.admission.won.contains(&entry.id);
        let fit = self
            .build_fit(entry, (discount, claim))
            .map_err(|held| match entry.work {
                // The pool keeps it for any machine, so no local work waits
                // for its turn.
                Work::PooledJob { .. } => held.unfit,
                _ => (self.builds).held((whole, takes_slot, entry.band), *held),
            })?;
        self.builds.passed(fit.pass);
        (self.rooms).start_build((memory, profile.as_ref()), slotted);
        self.jobs += u32::from(takes_slot);
        self.recovered &= !after_stop;
        self.admission.admit_build(entry, &fit);
        Ok(Weighed::Started)
    }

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
            Work::PooledJob { cost } => {
                let jobs = Some((&self.limits.jobs, self.jobs));
                bid_fit(
                    (builds, target, rooms),
                    jobs,
                    (entry, cost),
                    (discount, claim),
                )
            }
            Work::Job { cost } => {
                // A won job's claim counted it under the job limits.
                let won = self.admission.won.contains(&entry.id);
                let jobs = (!won).then_some((&self.limits.jobs, self.jobs));
                job_fits(
                    (builds, target, rooms),
                    jobs,
                    (entry, cost),
                    (discount, claim),
                )
            }
            _ => Ok(BuildFit::default()),
        }
    }

    fn admit_agent(&mut self, entry: &Waiting) {
        let Some(own) = self.own_slots(entry) else {
            return;
        };
        if entry.light {
            match light_hold(&self.limits.room) {
                Some(held) => self.admission.hold(entry, Some(held)),
                None => self.admission.admit(entry),
            }
            return;
        }
        if let Some(never) = never_admits(self.limits, entry.work) {
            self.admission.unadmittable.push((entry.id.clone(), never));
            return;
        }
        let won = self.admission.won.contains(&entry.id);
        match self.agent_fit(entry, own, won) {
            Ok(()) => self.start_agent(entry, own),
            Err(unfit) => self.admission.hold(entry, unfit.reported()),
        }
    }

    /// `None` where the pass leaves it out: a restore that waits for an update,
    /// or a stopped run while healthy readings have not recovered.
    fn own_slots(&self, entry: &Waiting) -> Option<usize> {
        match entry.work {
            Work::OneShot { after_stop: true } if !self.recovered => None,
            Work::Launch { .. } => Some(usize::from(self.admission.won.contains(&entry.id))),
            Work::OneShot { .. } | Work::Pooled => Some(0),
            Work::Restore {
                wake: Wake::Slot | Wake::Update { due: true },
                ..
            } => Some(0),
            Work::Restore {
                wake: Wake::Update { due: false },
                ..
            } => None,
            Work::Restore { .. } if self.admission.won.contains(&entry.id) => Some(1),
            Work::Restore { .. } if !self.recovered => None,
            Work::Restore { holds_slot, .. } => Some(usize::from(holds_slot)),
            Work::Job { .. } | Work::PooledJob { .. } | Work::Measured { .. } => None,
        }
    }

    /// No count holds back one the hub `won` for this machine.
    fn agent_fit(&self, entry: &Waiting, own: usize, won: bool) -> Result<(), Unfit> {
        // A one-shot run, such as a review, holds no heavy slot, so no count
        // limits it.
        let counted =
            !starts_in_won_slot(entry.work, won) && !matches!(entry.work, Work::OneShot { .. });
        if counted && let Some(held) = self.full_limit(entry, own) {
            return Err(Unfit::Held(held));
        }
        self.rooms.fits_agent()
    }

    fn full_limit(&self, entry: &Waiting, own: usize) -> Option<HeldBy> {
        let repository = entry.repository.as_ref();
        let in_repository = (repository).map_or(0, |id| self.used.get(id).copied().unwrap_or(0));
        full_limit(self.limits, repository, [self.total, in_repository], own)
    }

    fn start_agent(&mut self, entry: &Waiting, own: usize) {
        if !matches!(entry.work, Work::OneShot { .. }) {
            if let Some(repository) = entry.repository.as_ref() {
                *self.used.entry(repository.clone()).or_default() += 1 - own;
            }
            self.total += 1 - own;
        }
        self.rooms.start_agent();
        // Each healthy interval restarts one stopped agent or one-shot run.
        self.recovered &= !entry.work.waits_for_recovery();
        self.admission.admit(entry);
    }

    fn finish(mut self) -> Admission {
        let admitted = &self.admission.admitted;
        self.admission.grants = (self.limits.jobs_of_builds).grants(self.room_for_jobs(), admitted);
        self.admission.claimants = std::mem::take(&mut self.target.claimants);
        self.admission.assumed = Assumed {
            build: (self.target.budget.is_some()).then_some(self.target.unestimated),
            agent: self.limits.settled_agents,
        };
        self.admission.displaced = self.target.displaced();
        self.admission
    }
}

impl AdmissionPass<'_> {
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

struct Builds<'a> {
    timeline: &'a Timeline,
    waiting: bool,
    unestimated_waits: bool,
    booking: Option<Booking>,
    gated_jobs: bool,
    booked_job: bool,
    booked_band: Option<Band>,
    started_margins: Vec<u64>,
}

#[derive(Debug, Clone, Copy)]
struct Build {
    memory: Option<u64>,
    runs_for: Option<Duration>,
    job: bool,
}

/// The pass leaves out a stopped run while healthy readings have not recovered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Weighed {
    Started,
    LeftOut,
}

#[derive(Debug, Clone, Copy, Default)]
struct BuildFit {
    pass: Option<Pass>,
    may_use: Option<u64>,
}

#[derive(Debug, Clone)]
struct Held {
    unfit: Unfit,
    target: InTarget,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum InTarget {
    Short(i128),
    /// The running work it displaced has yet to give its memory back, with this
    /// much left beside it and the claims before it.
    Claimed(i128),
    Unweighed,
    /// No running build's end frees memory outside Shoal, so the build books no
    /// start.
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

    /// Any build ranked below one that waits without an estimate waits, so that
    /// one starts once room for it frees.
    fn fits(&self, build: Build) -> Result<Option<Pass>, Unfit> {
        if build.memory.is_none() && self.waiting {
            return Err(Unfit::Held(HeldBy::Unestimated));
        }
        if self.unestimated_waits {
            return Err(Unfit::Held(HeldBy::BehindUnestimated));
        }
        let (Some(booking), Some(memory)) = (self.booking, build.memory) else {
            return Ok(None);
        };
        match booking.passes(memory, build.runs_for) {
            Some(pass) if !self.takes_booked_slot(build, pass) => Ok(Some(pass)),
            _ => Err(Unfit::Held(HeldBy::BehindBooking {
                booked: self.booked_at(booking),
                ends: (build.runs_for).map(|runs_for| self.timeline.at(runs_for)),
            })),
        }
    }

    /// A job beside the booked one under `machine.max_jobs` holds a slot, or
    /// the busy CPU a further job waits for, past the booking.
    fn takes_booked_slot(&self, build: Build, pass: Pass) -> bool {
        let beside = matches!(pass, Pass::Beside(_));
        beside && build.job && self.booked_job && self.gated_jobs
    }

    /// A build counts as waiting only for memory, which every build takes,
    /// rather than a limit of its kind, such as `machine.max_jobs`.
    fn held(&mut self, (memory, job, band): (Option<u64>, bool, Band), held: Held) -> Unfit {
        let for_memory = matches!(
            held.unfit,
            Unfit::Held(HeldBy::Memory { .. } | HeldBy::Unestimated)
        );
        if !for_memory || held.target == InTarget::Outside {
            return held.unfit;
        }
        self.waiting = true;
        self.unestimated_waits |= memory.is_none();
        match (held.unfit, memory, self.booking) {
            (Unfit::Held(HeldBy::Memory { needed, left, .. }), Some(whole), None) => {
                self.booked_job = job;
                self.booked_band = Some(band);
                self.book((needed, whole), left, held.target)
            }
            (unfit, ..) => unfit,
        }
    }

    /// The booking counts the build `whole`, since running builds that end by
    /// then leave a smaller pool.
    fn book(&mut self, (needed, whole): (u64, u64), left: u64, target: InTarget) -> Unfit {
        let free = match target {
            // Its start waits only for the memory displaced work gives back.
            InTarget::Claimed(beside) => {
                self.booking = Some(Booking::now(beside));
                return Unfit::Held(HeldBy::Memory {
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
        Unfit::Held(HeldBy::Booked {
            needed,
            left,
            at,
            whole_machine: false,
        })
    }

    fn passed(&mut self, pass: Option<Pass>) {
        if let (Some(booking), Some(pass)) = (self.booking.as_mut(), pass) {
            booking.passed(pass);
        }
    }

    fn booked_at(&self, booking: Booking) -> Option<shoal_protocol::time::UnixTime> {
        match booking {
            Booking::At { after, .. } => Some(self.timeline.at(after)),
            Booking::Unknown => None,
        }
    }
}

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

/// Beside memory outside Shoal it needs room for all it uses, since what a
/// paused command holds already counts as Shoal's work.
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
    let needed = expected.unwrap_or(target.unestimated);
    let profile = target.profile(entry, needed, claim.as_ref());
    claimed(target, entry, claim)?;
    (rooms.fits_command(expected, &profile)).map_err(|unfit| target.held_after_claim(unfit))?;
    Ok(BuildFit { pass, may_use })
}

/// A `won` job's claim counted it under `machine.max_jobs` and the CPU rule
/// already, and it waited its turn as an offer, so only room holds it back.
fn job_fits(
    (builds, target, rooms): (&Builds, &mut Target, &Rooms),
    jobs: Option<(&JobLimits, u32)>,
    (entry, cost): (&Waiting, capacity::JobCost),
    (discount, claim): (u64, Option<Cost>),
) -> Result<BuildFit, Box<Held>> {
    let fit = turn_fit((builds, rooms), jobs, (cost, discount))?;
    claimed(target, entry, claim)?;
    (rooms.fits_job(cost)).map_err(|unfit| target.held_after_claim(unfit))?;
    Ok(fit)
}

fn bid_fit(
    (builds, target, rooms): (&Builds, &mut Target, &Rooms),
    jobs: Option<(&JobLimits, u32)>,
    (entry, cost): (&Waiting, capacity::JobCost),
    (discount, claim): (u64, Option<Cost>),
) -> Result<BuildFit, Box<Held>> {
    let fit = turn_fit((builds, rooms), jobs, (cost, discount))?;
    rooms.fits_job(cost)?;
    target.bid(entry, claim).map_err(Unfit::Held)?;
    Ok(fit)
}

fn turn_fit(
    (builds, rooms): (&Builds, &Rooms),
    jobs: Option<(&JobLimits, u32)>,
    (cost, discount): (capacity::JobCost, u64),
) -> Result<BuildFit, Box<Held>> {
    let build = Build {
        memory: cost.memory().map(|memory| memory + discount),
        runs_for: cost.estimate.and_then(|estimate| estimate.runs_for()),
        job: jobs.is_some(),
    };
    let pass = builds.fits(build)?;
    if let Some((limits, running)) = jobs {
        job_fit(limits, running)?;
    }
    let may_use = outside_fit(rooms, job_footprint(&cost))?;
    Ok(BuildFit { pass, may_use })
}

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

fn job_footprint(cost: &capacity::JobCost) -> Option<capacity::Footprint> {
    cost.estimate.as_ref().map(capacity::Footprint::of)
}

fn outside_fit(
    rooms: &Rooms,
    footprint: Option<capacity::Footprint>,
) -> Result<Option<u64>, Box<Held>> {
    (rooms.fits_beside_outside(footprint)).map_err(|unfit| Box::new(outside_held(unfit)))
}

fn outside_held(unfit: Unfit) -> Held {
    Held {
        unfit,
        target: InTarget::Outside,
    }
}

fn claimed(target: &mut Target, entry: &Waiting, claim: Option<Cost>) -> Result<(), Box<Held>> {
    match target.claim(entry, claim) {
        Some(held) => Err(target.held_short(held)),
        None => Ok(()),
    }
}

struct Target {
    budget: Option<Budget>,
    unestimated: u64,
    profiles: HashMap<QueueEntryId, Profile>,
    first_measured: bool,
    claimants: Vec<(QueueEntryId, Band)>,
}

impl Target {
    fn new(limits: &Limits) -> Self {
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
                budget.unestimated,
            )
        });
        Self {
            unestimated: budget.as_ref().map_or(0, |(_, unestimated)| *unestimated),
            profiles: limits.profiles.clone(),
            budget: budget.map(|(budget, _)| budget),
            first_measured: matches!(limits.measured, capacity::Room::Idle { .. }),
            claimants: Vec::new(),
        }
    }

    fn claim(&mut self, entry: &Waiting, cost: Option<Cost>) -> Option<HeldBy> {
        let cost = self.over_time(entry, cost);
        let first = self.first_measured;
        let budget = self.budget.as_mut()?;
        let runs_for = entry.work.runs_for();
        let needed = budget.needs_beside(entry.band, cost.clone(), runs_for);
        let claimed = budget.claim_build_guarded(entry.band, cost, runs_for);
        // A start that takes memory, or the exception, uses up the exception
        // of an idle machine; one that does neither leaves it to the next.
        // Either is a claimant.
        if claimed.is_ok() || first {
            self.first_measured = false;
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

    /// No step above what it claims as one number.
    fn over_time(&self, entry: &Waiting, cost: Option<Cost>) -> Cost {
        let cost = cost.unwrap_or(Cost::from(self.unestimated));
        match self.profiles.get(&entry.id) {
            Some(profile) => Cost {
                central: profile.capped(cost.central.highest()),
                ..cost
            },
            None => cost,
        }
    }

    fn profile(&self, entry: &Waiting, needed: u64, claim: Option<&Cost>) -> Profile {
        match self.profiles.get(&entry.id) {
            Some(profile) => {
                let central = claim.map_or(needed, |claim| claim.central.highest().min(needed));
                (profile.capped(central)).plus(&Profile::flat(needed - central))
            }
            None => Profile::flat(needed),
        }
    }

    /// Takes only memory no running work holds, or on an idle machine all that
    /// is left, and nothing where neither holds the job.
    fn bid(&mut self, entry: &Waiting, cost: Option<Cost>) -> Result<(), HeldBy> {
        let (cost, first) = (self.over_time(entry, cost), self.first_measured);
        let Some(budget) = self.budget.as_mut() else {
            return Ok(());
        };
        if let Err(left) = budget.claim_build_free(cost.clone())
            && !(first && budget.claim_all_free(entry.band))
        {
            let needed = budget.needs_beside(entry.band, cost, entry.work.runs_for());
            return Err(HeldBy::Memory {
                needed,
                left,
                whole_machine: false,
            });
        }
        self.first_measured = false;
        Ok(())
    }

    fn kept_free_for_builds(&self) -> Option<i128> {
        (self.budget.as_ref()).map(|budget| budget.kept_free() + i128::from(budget.builds_only()))
    }

    fn held_short(&self, held: HeldBy) -> Box<Held> {
        Box::new(Held {
            unfit: Unfit::Held(held),
            target: (self.kept_free_for_builds()).map_or(InTarget::Unweighed, InTarget::Short),
        })
    }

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

/// Only a launch has a failed state to turn to, and one that starts at once
/// never waits for the limits.
fn never_admits(limits: &Limits, work: Work) -> Option<Unadmittable> {
    let none = work == Work::Launch { at_once: false } && limits.global == Some(0);
    none.then_some(Unadmittable::NoHeavyAgents)
}

fn job_fit(limits: &JobLimits, running: u32) -> Result<(), Unfit> {
    if limits.fixed.is_some_and(|limit| running >= limit) {
        return Err(Unfit::Held(HeldBy::MaxJobs));
    }
    let Some(cpu) = limits.cpu else {
        return Ok(());
    };
    if running > limits.running {
        return Err(Unfit::Staggered);
    }
    cpu.fits_job(running).map_err(Unfit::Held)
}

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

/// A waiting job's cost may be as small as whatever room is left.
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

/// Memory admission measures the whole machine, so a repository's `dynamic`
/// adds no limit of its own.
fn repository_limit(limit: RunLimit) -> Option<u32> {
    match limit {
        RunLimit::Fixed(value) => Some(value.get()),
        RunLimit::Dynamic | RunLimit::Unlimited => None,
    }
}

impl Agents {
    /// A repository without its own value inherits the global one, which the
    /// machine limit already covers.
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

    /// What reads both the reading and the limits goes by one reading.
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
            unestimated: counted().unestimated_build(),
        });
        let room = capacity::agent_room(&sample, counted(), overload);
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
            paced: sample.paced,
            cap,
            margin_pool: counted().margin_reserve,
            held_machine: capacity::machine_hold(&sample, &measured.memory, overload),
            settled_agents: counted().settled_average(),
            ..Limits::new(room, capacity::measured_room(&sample, counted(), overload))
        };
        for id in repositories {
            if limits.repositories.contains_key(&id) {
                continue;
            }
            let resolved = daemon.settings().repository_settings(&id).await?;
            limits
                .repositories
                .insert(id, repository_limit(resolved.agents.max_heavy_running));
        }
        Ok((sample, limits))
    }

    /// The forge's waiting jobs are read only then.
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

    async fn measure(
        &self,
        daemon: &dyn Daemon,
        overload: &Overload,
        activities: Vec<Activity>,
    ) -> Result<(Measured, MachineCap, Vec<Activity>)> {
        let paths = self.admission_paths(daemon).await?;
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let memory = capacity::read_memory(
            overload,
            &self.host,
            daemon.memory().work_limit(),
            self.agent_queue.paused_swap(),
            self.memory_judged(overload).as_ref(),
        );
        let cap = memory.cap(overload);
        let activities: Vec<_> = (activities.into_iter())
            .map(|activity| cap.activity(activity))
            .collect();
        let counted = capacity::Agents::count(activities.iter().copied());
        let swap = SwapCover {
            free: self.host.disk_swap_free(),
            plans: self.may_plan_overlap(overload),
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
        let sample = capacity::sample(&paths, overload, (&memory, reserve), &self.host);
        let measured = Measured {
            sample,
            memory,
            swap,
        };
        Ok((measured, cap, activities))
    }

    pub(super) fn reserve_swap(&self) -> u64 {
        let swap_free = self.host.disk_swap_free();
        reserve_swap(&self.config.current().machine, swap_free)
    }

    fn job_cpu(&self, overload: &Overload) -> capacity::Cpu {
        let window = Duration::from_secs(overload.warning.cpu_sustained_seconds);
        let gap = crate::overload::sample_gap(overload);
        capacity::Cpu {
            busy: (self.busy_cpu).percent(tokio::time::Instant::now(), window, gap),
            level: overload.warning.cpu_used_percent,
        }
    }

    pub async fn disk_holds_back_starts(&self, daemon: &dyn Daemon) -> Result<bool> {
        let config = self.config.current();
        let paths = self.admission_paths(daemon).await?;
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let overload = &config.machine.overload;
        Ok(capacity::disk_low(
            capacity::least_disk(&self.host, &paths, overload).as_ref(),
            overload,
        ))
    }

    /// Daemon state first, then every workspace, then each repository's
    /// directory of workspaces, which also holds its seed and the workspaces it
    /// has none of yet.
    async fn admission_paths(&self, daemon: &dyn Daemon) -> Result<Vec<PathBuf>> {
        let repositories = daemon.repositories().list().await?;
        Ok(std::iter::once(self.paths.state.clone())
            .chain(daemon.spaces().workspace_paths().await?)
            .chain(repositories.into_iter().map(|repo| repo.workspaces_dir))
            .collect())
    }
}

mod rooms;

/// A pooled start's launch does, and the launch or restore an import of a space
/// handed over queued.
fn starts_in_won_slot(work: Work, won: bool) -> bool {
    won && matches!(work, Work::Launch { .. } | Work::Restore { .. })
}

/// Zero where `load` keeps the reserve in RAM.
pub(crate) fn reserve_swap(machine: &config::machine::Machine, swap_free: u64) -> u64 {
    match machine.swap_covers_reserve() {
        true => swap_free,
        false => 0,
    }
}

/// Beyond what they hold: their margins, pooled, and what they have yet to use
/// of their central predictions.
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SwapCover {
    pub free: u64,
    pub plans: bool,
    pub reserved: Reserved,
}

impl SwapCover {
    fn planned(self, machine: &config::machine::Machine) -> config::overload::OverrunMargin {
        machine.planned_overrun(if self.plans { self.free } else { 0 })
    }
}

pub(crate) fn covered_reserve(machine: &config::machine::Machine, swap: SwapCover) -> u64 {
    (swap.reserved.margins).min(reserve_swap(machine, swap.free))
}

/// Up to what the overrun margin leaves once swap holds the margins.
pub(crate) fn lent_to_builds(machine: &config::machine::Machine, swap: SwapCover) -> u64 {
    let margin = swap.planned(machine).bytes;
    (swap.reserved.central).min(margin.saturating_sub(covered_reserve(machine, swap)))
}

/// What the overrun margin leaves once swap holds the margins and the `lent`
/// bytes of the room.
pub(crate) fn planned_overrun(
    machine: &config::machine::Machine,
    swap: SwapCover,
    lent: u64,
) -> Overrun {
    let margin = swap.planned(machine);
    let held = covered_reserve(machine, swap).saturating_add(lent);
    Overrun::of(margin.bytes.saturating_sub(held), margin.lasts)
}
#[cfg(test)]
mod tests;
