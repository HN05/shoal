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
    slots::Slot,
    state::{AdmittedOneShot, OneShotWork},
    target::{Budget, Giver},
};
use crate::Agents;
use crate::capacity;
use crate::capacity::Activity;
use crate::capacity::Unfit;
use crate::config::MachineLimit;
use crate::config::RunLimit;
use crate::config::overload::Overload;
use crate::daemon::Daemon;
use crate::model::HeldBy;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_schedule::rank::Band;

/// The machine's agent limits and each repository's.
#[derive(Debug, Default)]
pub struct Limits {
    /// The machine's fixed slot count.
    pub global: Option<u32>,
    /// What measured memory and disk leave for an agent's start, under
    /// dynamic admission.
    pub room: Option<capacity::Room>,
    /// What measured memory and disk leave for a command's or seed build's
    /// start, under dynamic admission.
    pub measured: Option<capacity::Room>,
    pub repositories: HashMap<RepositoryId, Option<u32>>,
    /// The machine-wide limit free disk space sets while a fixed limit applies.
    pub disk: Option<u32>,
    /// The admitted one-shot runs, which hold no slot but count toward the disk
    /// limit.
    pub oneshots: usize,
    pub jobs: JobLimits,
    /// The running work that gives its memory back to higher-ranked work,
    /// in stop order, under dynamic admission.
    pub givers: Vec<Giver>,
    /// The memory the target set fills, under dynamic admission where
    /// readings leave a number of bytes free.
    pub budget: Option<capacity::Budget>,
    /// The pooled starts the hub granted this machine that have yet to
    /// start, each with its band, which take an agent's start of the
    /// target set ahead of the waiting entries, so running work below
    /// their band makes room for them. One whose launch waits among the
    /// entries goes by that launch's ID, which then claims nothing more.
    pub won: Vec<(QueueEntryId, Band)>,
}

/// The machine's limits on CI jobs, which agents' limits do not count.
#[derive(Debug, Default)]
pub struct JobLimits {
    /// The jobs starting or running.
    pub running: u32,
    /// `machine.max_jobs` when fixed.
    pub fixed: Option<u32>,
    /// The limit free disk space sets while `machine.max_jobs` is fixed.
    pub disk: Option<u32>,
    /// What measured memory and disk leave for a job's start, under dynamic
    /// admission.
    pub room: Option<capacity::Room>,
    /// The machine's busy CPU against the level a further job waits at,
    /// under dynamic admission.
    pub cpu: Option<capacity::Cpu>,
}

impl Limits {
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
    /// A command or seed build expected to use `expected` bytes; one
    /// protection stopped waits for healthy readings `after_stop`.
    Measured { expected: u64, after_stop: bool },
    /// A stopped agent's restore. `holds_slot` says its agent keeps its slot
    /// while it waits, as one whose wrapper waits for healthy readings does.
    Restore { holds_slot: bool, wake: Wake },
    /// A start the hub's pool offers this machine, which admission weighs
    /// as a heavy launch and holds a slot for while the machine bids. Its
    /// bid takes only memory no running work holds, so it displaces
    /// nothing until the hub grants it.
    Pooled,
}

impl Work {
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
            Wake::Update { .. } => Some(Grant::Update),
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
            Wake::Slot => true,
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
}

impl Admission {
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
    mut recovered: bool,
) -> Admission {
    let mut total = occupied.len();
    // What the disk limit counts: the slots and the one-shot runs.
    let mut writing = total + limits.oneshots;
    // Whether this pass admitted an agent or a job. Measured memory admits
    // nothing beside it, since the sample predates it.
    let mut started = false;
    // Whether this pass admitted an agent or a job, whose memory the
    // commands' room does not count until the next pass measures it.
    let mut unmeasured = false;
    let mut used: HashMap<&str, usize> = HashMap::new();
    for repository in occupied.iter().flatten() {
        *used.entry(repository.as_str()).or_default() += 1;
    }
    let mut jobs = limits.jobs.running;
    let mut measured = limits.measured.clone();
    let mut target = Target::new(limits);
    let mut admission = Admission::default();
    for (id, band) in &limits.won {
        target.claim_won(id, *band);
        admission.won.push(id.clone());
    }
    for entry in waiting {
        if let Work::Measured {
            expected,
            after_stop,
        } = entry.work
        {
            if after_stop && !recovered {
                continue;
            }
            // A fixed limit keeps dynamic admission's disk rule, under which
            // low disk holds back every command.
            if measured.is_none() && limits.disk.is_some() {
                admission.hold(entry, Some(HeldBy::Disk));
                continue;
            }
            // A fixed limit admits commands without measuring memory.
            let claimed = measured
                .is_some()
                .then(|| target.claim(entry, Some(expected)));
            if let Some(held) = claimed.flatten() {
                admission.hold(entry, Some(held));
                continue;
            }
            if measured.is_some() && unmeasured {
                continue;
            }
            if let Some(room) = &measured
                && let Err(held) = room.fits_measured(expected)
            {
                admission.hold(entry, held);
                continue;
            }
            measured = measured.map(|room| room.after_measured(expected));
            started = true;
            recovered &= !after_stop;
            admission.admitted.push(entry.id.clone());
            continue;
        }
        if let Work::Job { cost } = entry.work {
            if let Some(held) = full_job_limit(&limits.jobs, jobs) {
                admission.hold(entry, Some(held));
                continue;
            }
            if let Some(Err(held)) = limits.jobs.cpu.map(|cpu| cpu.fits_job(jobs)) {
                admission.hold(entry, Some(held));
                continue;
            }
            // A fixed `machine.max_jobs` admits jobs without measuring memory.
            let claimed = (limits.jobs.room.is_some()).then(|| target.claim(entry, cost.memory));
            if let Some(held) = claimed.flatten() {
                admission.hold(entry, Some(held));
                continue;
            }
            let room = limits.jobs.room.as_ref();
            if let Err(held) = measured_fit(room, started, |room| room.fits_job(cost)) {
                admission.hold(entry, held);
                continue;
            }
            (started, unmeasured) = (true, true);
            jobs += 1;
            admission.admitted.push(entry.id.clone());
            continue;
        }
        let own = match entry.work {
            // Admitted above, under their own limits.
            Work::Job { .. } | Work::Measured { .. } => continue,
            Work::OneShot { after_stop: true } if !recovered => continue,
            Work::Launch { .. } | Work::OneShot { .. } | Work::Pooled => 0,
            Work::Restore {
                wake: Wake::Slot | Wake::Update { due: true },
                ..
            } => 0,
            Work::Restore {
                wake: Wake::Update { due: false },
                ..
            } => continue,
            Work::Restore { .. } if !recovered => continue,
            Work::Restore { holds_slot, .. } => usize::from(holds_slot),
        };
        if entry.light {
            match light_hold(limits, writing) {
                Some(held) => admission.hold(entry, Some(held)),
                None => {
                    writing += 1;
                    admission.admitted.push(entry.id.clone());
                }
            }
            continue;
        }
        if let Some(never) = never_admits(limits, entry.work) {
            admission.unadmittable.push((entry.id.clone(), never));
            continue;
        }
        let repository = entry.repository.as_ref();
        let in_repository = repository.map_or(0, |id| used.get(id.as_str()).copied().unwrap_or(0));
        // A one-shot run, such as a review, holds no heavy slot, so of the
        // fixed limits only the disk's applies to it.
        let full = match entry.work {
            Work::OneShot { .. } => full_disk(limits, writing),
            _ => full_limit(limits, repository, [total, writing, in_repository], own),
        };
        // An entry a fixed limit holds takes no memory from other work, and
        // waits for a slot, which making room frees whatever memory holds
        // it too.
        if let Some(held) = full {
            admission.hold(entry, Some(held));
            continue;
        }
        // An entry admitted without measuring memory takes none either.
        let claimed = match entry.work {
            _ if limits.room.is_none() || admission.won.contains(&entry.id) => Ok(false),
            Work::Pooled => target.bid(entry),
            _ => target.claim(entry, None).map_or(Ok(false), Err),
        };
        let displaces = match claimed {
            Ok(displaces) => displaces,
            Err(held) => {
                admission.hold(entry, Some(held));
                continue;
            }
        };
        if let Err(held) = measured_fit(limits.room.as_ref(), started, capacity::Room::fits_agent) {
            admission.hold(entry, held);
            continue;
        }
        if !matches!(entry.work, Work::OneShot { .. }) {
            if let Some(repository) = repository {
                *used.entry(repository.as_str()).or_default() += 1 - own;
            }
            total += 1 - own;
        }
        writing += 1 - own;
        (started, unmeasured) = (true, true);
        // Each healthy interval restarts one stopped agent or one-shot run.
        recovered &= !entry.work.waits_for_recovery();
        if displaces {
            admission.displacing.insert(entry.id.clone());
        }
        admission.admitted.push(entry.id.clone());
    }
    admission.claimants = std::mem::take(&mut target.claimants);
    admission.agent_memory = target.budget.is_some().then_some(target.agent);
    admission.displaced = target.displaced();
    admission
}

/// The target set's budget as one admission pass fills it, under dynamic
/// admission while measured memory leaves a number of bytes free.
struct Target {
    budget: Option<Budget>,
    /// What an agent's start is expected to use.
    agent: u64,
    /// Whether a command or seed build that does not fit takes all that is
    /// left, as the first one starts whatever its estimate while no job or
    /// command runs.
    first_measured: bool,
    /// Whether a job that does not fit takes all that is left, as the first
    /// one starts on an idle machine.
    first_job: bool,
    /// Whether an agent's start that does not fit takes all that is left,
    /// as an idle machine admits one agent whatever its memory.
    first_agent: bool,
    /// The entries whose claims the budget granted, with their bands.
    claimants: Vec<(QueueEntryId, Band)>,
}

impl Target {
    fn new(limits: &Limits) -> Self {
        let idle = |room: Option<&capacity::Room>| room == Some(&capacity::Room::Idle);
        let budget = limits.budget.map(|budget| {
            let givers = limits.givers.clone();
            (
                Budget::new((budget.free, budget.deficit), givers),
                budget.agent,
            )
        });
        Self {
            agent: budget.as_ref().map_or(0, |(_, agent)| *agent),
            budget: budget.map(|(budget, _)| budget),
            first_measured: idle(limits.measured.as_ref()),
            first_job: idle(limits.jobs.room.as_ref()),
            first_agent: idle(limits.room.as_ref()),
            claimants: Vec::new(),
        }
    }

    /// Take what `entry` is expected to use, `memory` or else an agent's
    /// start, returning what holds it back when it falls outside the
    /// target set.
    fn claim(&mut self, entry: &Waiting, memory: Option<u64>) -> Option<HeldBy> {
        let needed = memory.unwrap_or(self.agent);
        let first = match entry.work {
            Work::Measured { .. } => self.first_measured,
            Work::Job { .. } => self.first_job,
            Work::Launch { .. } | Work::Restore { .. } | Work::OneShot { .. } | Work::Pooled => {
                self.first_agent
            }
        };
        let budget = self.budget.as_mut()?;
        let claimed = budget.claim(entry.band, needed);
        // A start that takes memory, or the exception, uses up the exceptions
        // of an idle machine; one that does neither leaves them to the next.
        // Only a command or job uses up the commands' own, which holds while
        // no command or job runs, beside agents too. Either is a claimant.
        if claimed.is_ok() || first {
            (self.first_job, self.first_agent) = (false, false);
            if matches!(entry.work, Work::Measured { .. } | Work::Job { .. }) {
                self.first_measured = false;
            }
            self.claimants.push((entry.id.clone(), entry.band));
        }
        let left = claimed.err()?;
        if first {
            budget.claim_all(entry.band);
            return None;
        }
        Some(HeldBy::Memory { needed, left })
    }

    /// Take an agent's start for the pooled start `entry` bids for, from
    /// what no running work holds, so the bid displaces nothing. Returns
    /// whether the start, once won, must displace running work to fit, or
    /// what holds it back where even that leaves no room.
    fn bid(&mut self, entry: &Waiting) -> Result<bool, HeldBy> {
        let (needed, first) = (self.agent, self.first_agent);
        let Some(budget) = self.budget.as_mut() else {
            return Ok(false);
        };
        if let Err(left) = budget.clone().claim(entry.band, needed)
            && !first
        {
            return Err(HeldBy::Memory { needed, left });
        }
        (self.first_job, self.first_agent) = (false, false);
        // An idle machine's exception displaces nothing, as nothing runs.
        Ok(!budget.claim_free(needed) && !first)
    }

    /// Take an agent's start for the pooled start `id` the hub granted
    /// this machine, of `band`, which starts whatever is left: the running
    /// work below its band that it needs falls out.
    fn claim_won(&mut self, id: &QueueEntryId, band: Band) {
        let Some(budget) = self.budget.as_mut() else {
            return;
        };
        if budget.claim(band, self.agent).is_err() {
            budget.claim_all(band);
        }
        self.claimants.push((id.clone(), band));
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

/// What holds back a light agent: only a critical or missing reading, or disk
/// past the limit it sets beside the `writing` slots and one-shot runs.
fn light_hold(limits: &Limits, writing: usize) -> Option<HeldBy> {
    if let Some(capacity::Room::Held(held)) = &limits.room {
        return Some(held.clone());
    }
    full_disk(limits, writing)
}

/// The disk limit a start beside the `writing` slots and one-shot runs
/// would exceed.
fn full_disk(limits: &Limits, writing: usize) -> Option<HeldBy> {
    let full = limits.disk.is_some_and(|limit| writing >= limit as usize);
    full.then_some(HeldBy::Disk)
}

/// Whether a start fits what measured memory and disk leave, under dynamic
/// admission. None fits beside one this pass `started` already.
fn measured_fit(
    room: Option<&capacity::Room>,
    started: bool,
    fits: impl FnOnce(&capacity::Room) -> Result<(), Unfit>,
) -> Result<(), Unfit> {
    match room {
        None => Ok(()),
        Some(_) if started => Err(None),
        Some(room) => fits(room),
    }
}

/// The fixed limit a job's start beside `running` jobs would exceed.
fn full_job_limit(limits: &JobLimits, running: u32) -> Option<HeldBy> {
    let full = |limit: Option<u32>| limit.is_some_and(|limit| running >= limit);
    if full(limits.fixed) {
        Some(HeldBy::MaxJobs)
    } else if full(limits.disk) {
        Some(HeldBy::Disk)
    } else {
        None
    }
}

/// The fixed limit an agent's start in `repository` would exceed. `own` of the
/// repository's `used` slots are the entry's own already. A chat without a
/// repository meets the machine's limits alone.
fn full_limit(
    limits: &Limits,
    repository: Option<&RepositoryId>,
    [total, writing, used]: [usize; 3],
    own: usize,
) -> Option<HeldBy> {
    let full = |count: usize, limit: Option<u32>| {
        limit.is_some_and(|limit| count.saturating_sub(own) >= limit as usize)
    };
    if full(total, limits.global) {
        Some(HeldBy::MaxHeavyAgents)
    } else if full(writing, limits.disk) {
        Some(HeldBy::Disk)
    } else if full(used, repository.and_then(|id| limits.repository(id))) {
        Some(HeldBy::RepositoryLimit)
    } else {
        None
    }
}

/// Whether `limits` admit some job beside the `occupied` slots: one under
/// any fixed limit, and under dynamic admission one that needs no more than
/// whatever room is left, since a waiting job's cost may be that small.
pub fn room_for_a_job(occupied: &[Option<RepositoryId>], limits: &Limits) -> bool {
    let probe = [Waiting {
        id: QueueEntryId::from(String::new()),
        repository: Some(String::new().into()),
        work: Work::Job {
            cost: capacity::JobCost { memory: Some(0) },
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
        OneShotWork::Measured(measured) => Activity::Measured {
            expected: measured.expected,
            using: oneshot.using,
        },
    }
}

/// A repository's configured value as a slot count. Dynamic admission
/// measures the whole machine, so it adds no repository limit of its own.
fn repository_limit(limit: RunLimit) -> Option<u32> {
    match limit {
        RunLimit::Fixed(value) => Some(value.get()),
        RunLimit::Dynamic | RunLimit::Unlimited => None,
    }
}

impl Agents {
    /// The global limits given the agents' `slots` and the `jobs` in use,
    /// each named repository's effective limit, and the disk limit when any
    /// of them is fixed. A repository without its own value inherits the
    /// global one, which the machine limit already covers.
    pub async fn agent_limits(
        &self,
        daemon: &dyn Daemon,
        repositories: Vec<RepositoryId>,
        slots: &[Slot],
        jobs: &[Activity],
    ) -> Result<Limits> {
        let config = self.config.current();
        let overload = &config.machine.overload;
        let global = config.machine.max_heavy_agents;
        let max_jobs = config.machine.max_jobs;
        let (activities, oneshots) = self.activities(slots, jobs);
        let readings = match [global, max_jobs].contains(&MachineLimit::Dynamic) {
            true => Some(self.measure(daemon, overload, &activities).await?),
            false => None,
        };
        let counted = || capacity::Agents::count(activities.iter().copied());
        let dynamic = (readings.as_ref()).filter(|_| global == MachineLimit::Dynamic);
        let commands =
            dynamic.map(|(sample, _)| capacity::measured_room(*sample, counted(), overload));
        // Dynamic job admission fills the target too, under a fixed agent
        // limit.
        let budget = (readings.as_ref())
            .and_then(|(sample, _)| capacity::budget(*sample, counted(), overload));
        let measured = readings.map(|(_, room)| room);
        let mut limits = Limits {
            global: global.fixed(),
            room: measured.clone().filter(|_| global == MachineLimit::Dynamic),
            measured: commands,
            repositories: HashMap::new(),
            disk: None,
            oneshots,
            jobs: JobLimits {
                running: jobs.len().try_into().unwrap_or(u32::MAX),
                fixed: max_jobs.fixed(),
                disk: None,
                room: measured.filter(|_| max_jobs == MachineLimit::Dynamic),
                cpu: (max_jobs == MachineLimit::Dynamic).then(|| self.job_cpu(overload)),
            },
            givers: Vec::new(),
            budget,
            won: Vec::new(),
        };
        for id in repositories {
            if limits.repositories.contains_key(&id) {
                continue;
            }
            let layers = daemon.settings().repository_layers(&id).await?;
            let resolved = config.resolve(&layers)?;
            limits
                .repositories
                .insert(id, repository_limit(resolved.agent.max_heavy_running));
        }
        if global.fixed().is_some() || limits.repositories.values().any(Option::is_some) {
            limits.disk = self.disk_limit(daemon, overload, slots.len()).await?;
        }
        if limits.jobs.fixed.is_some() {
            limits.jobs.disk = self.disk_limit(daemon, overload, jobs.len()).await?;
        }
        Ok(limits)
    }

    /// Whether some CI job could start now beside the agents and jobs in
    /// use; the forge's waiting jobs are read only then.
    pub async fn job_could_start(&self, daemon: &dyn Daemon) -> Result<bool> {
        let records = self.records.clone();
        let any_runner = (self.store)
            .read(move |db| records.jobs().runners_registered(db))
            .await?;
        if !any_runner {
            return Ok(false);
        }
        let light = self.light(daemon).await?;
        let slots = self.occupied_slots(daemon, &HashSet::new(), &light).await?;
        let jobs = daemon.jobs().job_activities().await?;
        let limits = self.agent_limits(daemon, Vec::new(), &slots, &jobs).await?;
        let occupied: Vec<_> = slots.into_iter().map(|slot| slot.repository).collect();
        Ok(room_for_a_job(&occupied, &limits))
    }

    /// What the agents' `slots`, the `jobs` and the admitted one-shot runs
    /// do to measured memory, with how many one-shot runs are admitted.
    pub fn activities(&self, slots: &[Slot], jobs: &[Activity]) -> (Vec<Activity>, usize) {
        // A one-shot run holds no slot, but uses the machine's memory.
        let admitted = self.agent_queue.admitted_oneshots();
        let oneshots = admitted.len();
        let activities = (slots.iter())
            .map(|slot| slot.activity)
            .chain(jobs.iter().copied())
            .chain(admitted.into_iter().map(oneshot_activity))
            .collect();
        (activities, oneshots)
    }

    /// A reading of the machine's memory and disk, and what it leaves
    /// beside the slots `activities` use.
    pub async fn measure(
        &self,
        daemon: &dyn Daemon,
        overload: &Overload,
        activities: &[Activity],
    ) -> Result<(capacity::HostSample, capacity::Room)> {
        let paths = self.admission_paths(daemon).await?;
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let memory = (daemon.memory(), self.agent_queue.paused_swap());
        let sample = capacity::sample(&paths, overload, memory, &self.free_space);
        let agents = capacity::Agents::count(activities.iter().copied());
        Ok((sample, capacity::room(sample, agents, overload)))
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
    /// agent's beside running work: below the warning threshold, or unread,
    /// with disk protection on.
    pub async fn disk_holds_back_starts(&self, daemon: &dyn Daemon) -> Result<bool> {
        let config = self.config.current();
        let paths = self.admission_paths(daemon).await?;
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let overload = &config.machine.overload;
        Ok(capacity::disk_low(
            self.free_space.least(&paths, overload),
            overload,
        ))
    }

    /// The limit free disk space sets for `used` slots beside a fixed limit.
    async fn disk_limit(
        &self,
        daemon: &dyn Daemon,
        overload: &Overload,
        used: usize,
    ) -> Result<Option<u32>> {
        let paths = self.admission_paths(daemon).await?;
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        Ok(capacity::disk_limit(
            self.free_space.least(&paths, overload),
            used.try_into().unwrap_or(u32::MAX),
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

#[cfg(test)]
mod tests;
