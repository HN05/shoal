use shoal_ids::cache_claim_ids::CacheClaimId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        Mutex as StdMutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use tokio::sync::{Notify, futures::Notified, oneshot, watch};

mod entry_waits;
use entry_waits::EntryWaits;

use super::Grant;
use super::cache_needs::CacheNeeds;
use super::concurrency::PerJob;
use super::target::CommandHold;
use super::waits::{self, Hold, Tally, WaitReason};
use crate::capacity::{Footprint, MachineCap};
use shoal_curves::{Forecast, Profile};
use shoal_daemon_base::blockers::{Lookup, Lookups, Target};
use shoal_daemon_base::jobs::AdmittedJob;
use shoal_daemon_base::run_usage::Interruptions;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::runs::{CommandKey, CommandStop, Estimate, Predicted};
use shoal_protocol::time::UnixTime;
use shoal_schedule::{exclusive::Need, overlap::Spent, overrun::PAUSE_LIMIT};

/// Should the caller that records its chat never attach it.
const ATTACH_KEEP: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct AgentQueue {
    holds: StdMutex<HashMap<QueueEntryId, usize>>,
    attach_keeps: StdMutex<HashMap<QueueEntryId, Instant>>,
    /// Every process of the stopped agent has stopped. The grant is what
    /// admitted the restore, once admission did.
    restore_links: StdMutex<HashMap<ExecutionId, Option<Grant>>>,
    /// Those of `restore_links` that a place a terminal restored holds rather
    /// than a wrapper.
    place_links: StdMutex<HashSet<ExecutionId>>,
    /// The agent checks the epoch as it takes over.
    recovery_starts: StdMutex<HashMap<QueueEntryId, u64>>,
    oneshots: StdMutex<OneShots>,
    commands: watch::Sender<u64>,
    job_jobservers: StdMutex<HashMap<SpaceId, jobs::RunJobs>>,
    job_admissions: StdMutex<HashMap<QueueEntryId, AdmittedJob>>,
    entry_waits: StdMutex<EntryWaits>,
    waits: StdMutex<HashMap<QueueEntryId, Tally>>,
    /// Their last start failed because this machine did not reach the hub.
    hub_waits: StdMutex<HashSet<QueueEntryId>>,
    place_waits: StdMutex<HashMap<QueueEntryId, Instant>>,
    /// The idle sweep has yet to acknowledge them.
    displaced_agents: StdMutex<Displaced>,
    displaced: Notify,
    wake: Notify,
    patience_ends: StdMutex<Option<UnixTime>>,
    suspended: AtomicBool,
    /// From the sleep's announcement until the machine fully wakes, so a dark
    /// wake starts nothing.
    asleep: AtomicBool,
    disk_emergency: AtomicBool,
    disk_stop: watch::Sender<Option<crate::model::Protection>>,
    /// While the user is away from a machine whose `keep_awake` admits nothing
    /// new then.
    away: AtomicBool,
    paused: StdMutex<Option<UnixTime>>,
    warned: AtomicBool,
    /// `shoal queue` lists what each running build reserves as admission does.
    counting: StdMutex<running::Counting>,
    /// No record keeps a pooled start's blockers here to forget, and a start
    /// claimed since waits for them no longer.
    forge_cleared: StdMutex<HashSet<PooledTarget>>,
    /// Protection's thread weighs it.
    passed: StdMutex<overruns::Passed>,
    pause_yields: StdMutex<pause_yields::PauseYields>,
    command_waits: StdMutex<shoal_schedule::dependencies::Graph>,
    /// Held from the claim of a run's exclusive caches to its admission.
    pub(super) claiming: tokio::sync::Mutex<()>,
    ended_claims: StdMutex<Vec<CacheClaimId>>,
}

pub type PooledTarget = (QueueEntryId, u64, Target);

/// Also the starts this machine bid for that it has not recorded yet, whose
/// claim reads what was found cleared for them.
#[derive(Debug, Default)]
pub struct PooledWaits {
    pub offered: HashSet<PooledTarget>,
    pub claiming: HashSet<QueueEntryId>,
}

impl PooledWaits {
    pub fn targets(&self) -> impl Iterator<Item = &Target> {
        self.offered.iter().map(|(_, _, target)| target)
    }

    fn keeps(&self, blocker: &PooledTarget) -> bool {
        self.offered.contains(blocker) || self.claiming.contains(&blocker.0)
    }
}

#[derive(Default)]
struct OneShots {
    next: u64,
    runs: BTreeMap<OneShotNumber, OneShot>,
    arrivals: arrivals::KeptArrivals,
}

/// It holds no heavy slot, but its memory counts.
struct OneShot {
    repository: RepositoryId,
    serving: Option<Serving>,
    work: OneShotWork,
    using: u64,
    processes: Option<RunProcesses>,
    arrival: Arrival,
    after_stop: bool,
    admitted: watch::Sender<Option<Instant>>,
    stop: Option<StopRun>,
    /// `None` for a run that cannot pause, such as a seed build.
    pause: Option<PauseRun>,
    end: Option<EndRun>,
    pause_state: PauseState,
    /// `using` counts it while the run runs and leaves it out while it is
    /// paused. All of `using` where a process tree's sum reads it, which shows
    /// none of it in RAM.
    swapped: u64,
    /// Active page cache of `using`, which outlasts the run.
    cached: u64,
    spent: Option<Spent>,
    pauses: Vec<Duration>,
    stopped_for: Option<CommandStop>,
    backfilled: bool,
    /// `shoal queue start` or `--now` started it, whatever the limits, so it
    /// gives no memory back to higher-ranked work.
    by_hand: bool,
    /// The bytes an idle machine let it use as its margin gave way to memory
    /// outside Shoal. `None` where its whole estimate fit.
    may_use: Option<u64>,
    jobs: Option<jobs::RunJobs>,
    at_start: Option<jobs::AtStart>,
    /// `None` for a run whose key has too few earlier runs, or whose start the
    /// daemon missed without a curve from its wrapper.
    forecast: Option<Forecast>,
    least_predicted: Option<Predicted>,
    interruptions: Interruptions,
    configured_to_pause: bool,
    long_run_reported: bool,
    claim: Option<CacheClaimId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Admitted {
    /// Its estimate, or what an idle machine let it use as its margin gave way.
    pub estimate: Option<u64>,
    pub pauses: Vec<Duration>,
    pub stop: Option<CommandStop>,
    pub predicted: Option<Predicted>,
    pub per_job: Option<PerJob>,
    pub after_stop: bool,
    pub shortfall: Option<u64>,
    pub execution: Option<ExecutionId>,
}

impl Admitted {
    pub fn estimate_at(&self, jobs: Option<u32>) -> Option<u64> {
        let counted = (self.per_job.zip(jobs)).and_then(|(per_job, jobs)| per_job.counted(jobs));
        counted.or(self.estimate)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PauseState {
    #[default]
    Running,
    /// Until its wrapper reports that the pause's reclaim ended, it neither
    /// resumes nor gives more back.
    Reclaiming {
        since: Instant,
    },
    Paused {
        since: Instant,
    },
}

impl PauseState {
    pub fn paused(self) -> bool {
        self != Self::Running
    }

    fn since(self) -> Option<Instant> {
        match self {
            Self::Running => None,
            Self::Reclaiming { since } | Self::Paused { since } => Some(since),
        }
    }

    fn reclaimed(self) -> Self {
        match self {
            Self::Reclaiming { since } => Self::Paused { since },
            other => other,
        }
    }
}

impl OneShot {
    fn end_pause(&mut self) {
        if let Some(since) = self.pause_state.since() {
            self.pauses.push(since.elapsed());
        }
        self.pause_state = PauseState::Running;
        // A rate from before the pause would count the time it was frozen.
        self.spent = None;
    }

    /// The caller must call it once the lock is released.
    fn take_stop(&mut self, cause: CommandStop) -> Option<StopRun> {
        let stop = self.stop.take()?;
        self.stopped_for = Some(cause);
        Some(stop)
    }

    fn kept(&self) -> Admitted {
        let mut pauses = self.pauses.clone();
        pauses.extend(self.pause_state.since().map(|since| since.elapsed()));
        Admitted {
            estimate: match &self.work {
                OneShotWork::Measured(measured) => (measured.expected())
                    .map(|expected| self.may_use.map_or(expected, |may| expected.min(may))),
                OneShotWork::Review => None,
            },
            pauses,
            stop: self.stopped_for.clone(),
            predicted: self.least_predicted,
            per_job: match &self.work {
                OneShotWork::Measured(measured) => measured.per_job,
                OneShotWork::Review => None,
            },
            after_stop: self.after_stop,
            shortfall: self.forecast.as_ref().and_then(Forecast::shortfall),
            execution: match &self.processes {
                Some(RunProcesses::Execution(execution)) => Some(execution.clone()),
                Some(RunProcesses::Group(_)) | None => None,
            },
        }
    }

    /// Leaves its pauses out.
    fn active(&self) -> Option<Duration> {
        self.active_at(Instant::now())
    }

    fn active_at(&self, now: Instant) -> Option<Duration> {
        let admitted = now.saturating_duration_since((*self.admitted.borrow())?);
        let pausing = (self.pause_state.since()).map(|since| now.saturating_duration_since(since));
        let paused = self.pauses.iter().chain(&pausing).sum::<Duration>();
        Some(admitted.saturating_sub(paused))
    }

    fn runs_for(&self) -> Option<Duration> {
        let OneShotWork::Measured(measured) = &self.work else {
            return None;
        };
        let runs_for = measured.estimate?.runs_for();
        super::timeline::remaining(runs_for, self.active().unwrap_or_default())
    }

    fn pausable(&self) -> bool {
        self.admitted.borrow().is_some()
            && self.stop.is_some()
            && self.pause.is_some()
            && !self.pause_state.paused()
            && self.pause_limit().is_some()
    }

    fn pause_limit(&self) -> Option<Duration> {
        let limit = self.interruptions.pause_limit(PAUSE_LIMIT);
        limit.filter(|_| self.configured_to_pause)
    }

    /// Cancelling a waiting run takes its stop, which keeps admission from
    /// starting it before its connection learns of the cancel.
    fn waits(&self) -> bool {
        self.admitted.borrow().is_none() && self.stop.is_some()
    }

    /// A paused command counts at what it has yet to use beyond what it holds
    /// in RAM, and at least at what it holds in swap, which its resume brings
    /// back.
    fn weight(&self) -> Option<u64> {
        let OneShotWork::Measured(_) = &self.work else {
            return None;
        };
        if !self.pause_state.paused() {
            return self.expected();
        }
        let expected = self.expected().unwrap_or(0);
        Some((expected.saturating_sub(self.using)).max(self.swapped))
    }

    /// A paused command uses at least what it holds in RAM and in swap.
    fn footprint(&self) -> Option<Footprint> {
        let OneShotWork::Measured(_) = &self.work else {
            return None;
        };
        let estimated = self.expected().map(|whole| Footprint {
            whole,
            central: whole.saturating_sub(self.margin()),
        });
        if !self.pause_state.paused() {
            return estimated;
        }
        let holds = self.using.saturating_add(self.swapped);
        Some(estimated.unwrap_or_default().at_least(holds))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Displaced {
    /// The entries of a higher band whose claims displaced it, one list per
    /// pass.
    pub agents: HashMap<ExecutionId, Vec<Vec<QueueEntryId>>>,
    /// They never claim again, so each holds the displacements it was among.
    pub admitted: HashSet<QueueEntryId>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct LongPauses(Vec<OneShotNumber>);

fn expired_pauses<T: Copy>(paused: &[(T, Instant, Duration)], now: Instant) -> Vec<T> {
    (paused.iter())
        .filter(|(_, since, limit)| now.saturating_duration_since(*since) >= *limit)
        .map(|(number, ..)| *number)
        .collect()
}

type PauseRun = Box<dyn Fn(Pausing) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pausing {
    Pause(String),
    Resume,
    Cancel(String),
}

/// Decides how admission weighs it and where protection stops it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "a queue holds a few one-shot runs"
)]
pub enum OneShotWork {
    /// It goes first under load, since it starts over at no loss.
    Review,
    Measured(Measured),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    pub kind: MeasuredKind,
    pub estimate: Option<Estimate>,
    pub per_job: Option<PerJob>,
    pub needs: CacheNeeds,
    pub exclusive: Vec<Need<String>>,
}

impl Measured {
    pub fn expected(&self) -> Option<u64> {
        self.estimate.map(|estimate| estimate.memory)
    }

    pub fn margin(&self) -> u64 {
        let margin = self.estimate.and_then(|estimate| estimate.margin);
        margin.map_or(0, |margin| margin.memory)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeasuredKind {
    Command(CommandKey),
    SeedBuild { space: SpaceId, cache: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunProcesses {
    Execution(ExecutionId),
    Group(u32),
}

pub struct RunningMeasured {
    pub id: QueueEntryId,
    pub repository: RepositoryId,
    pub space: Option<SpaceId>,
    pub running_for: Duration,
    pub active: Duration,
    pub runs_for: Option<Duration>,
    pub using: u64,
    pub expected: u64,
    pub margin: u64,
    /// Bytes its reading does not show in RAM: what it holds in swap, or all of
    /// it where a process tree's sum reads it.
    pub swapped: u64,
    /// Active page cache, which outlasts the run: its end frees none of it.
    pub cached: u64,
    pub pause: PauseState,
    pub backfilled: bool,
    pub by_hand: bool,
    pub interruptions: Interruptions,
    /// Its margin included, where its curve matches earlier runs of its key.
    pub rest: Option<Profile>,
}

pub struct PredictedRun<'a> {
    pub counted: u64,
    pub using: u64,
    /// Kept until it ends whatever its rest predicts: its margin, and what its
    /// end leaves in RAM.
    pub kept: u64,
    pub rest: Option<&'a Profile>,
}

impl PredictedRun<'_> {
    /// Never above what it counts at, below what it holds now in the first
    /// step, or below what it keeps until it ends.
    pub fn usage(&self) -> Profile {
        let Some(rest) = self.rest else {
            return Profile::flat(self.counted);
        };
        let kept = self.kept.min(self.counted);
        (rest.capped(self.counted).at_least(kept)).holding_now(self.using)
    }

    pub fn relief(&self) -> Profile {
        self.usage().map(|bytes| self.counted.saturating_sub(bytes))
    }
}

impl RunningMeasured {
    pub fn usage(&self) -> Profile {
        self.predicted().usage()
    }

    pub fn relief(&self) -> Profile {
        self.predicted().relief()
    }

    fn predicted(&self) -> PredictedRun<'_> {
        PredictedRun {
            counted: self.counted(),
            using: self.using,
            kept: (self.swapped.saturating_add(self.cached)).saturating_add(self.margin),
            rest: self.rest.as_ref(),
        }
    }

    /// A command blocked on another's lock grows only once that one ends.
    fn defer(&mut self, by: Duration) {
        let rest = (self.rest.take()).unwrap_or_else(|| Profile::flat(self.counted()));
        self.rest = Some(rest.deferred(by, self.using));
    }

    fn counted(&self) -> u64 {
        self.expected.max(self.using)
    }

    pub fn capped(self, cap: MachineCap) -> Self {
        let (expected, margin) = cap.split((self.expected, self.margin));
        Self {
            expected,
            margin,
            ..self
        }
    }
}

pub struct AdmittedOneShot {
    pub repository: RepositoryId,
    pub work: OneShotWork,
    pub expected: Option<u64>,
    pub margin: u64,
    pub running_for: Duration,
    pub using: u64,
    pub paused: bool,
}

type StopRun = Box<dyn FnOnce(&str) + Send + Sync>;

type EndRun = Box<dyn FnOnce(&EndCause) -> Ending + Send + Sync>;

/// Closes once the command was kept for `shoal resume` or hung up first.
pub type Ending = oneshot::Receiver<()>;

pub enum OneShotStop {
    Newest,
    All,
}

pub struct WaitingOneShot {
    pub id: QueueEntryId,
    pub repository: RepositoryId,
    pub serving: Option<Serving>,
    pub work: OneShotWork,
    pub weight: Option<u64>,
    /// A paused command's `weight` leaves out what it holds.
    pub footprint: Option<Footprint>,
    pub runs_for: Option<Duration>,
    pub requested_at: UnixTime,
    pub after_stop: bool,
    /// Its run's record keeps a resume's wait.
    pub resume: bool,
    pub profile: Option<Profile>,
}

#[derive(Clone)]
pub struct Serving {
    pub space: SpaceId,
    /// The sequence number of the newest queue entry when it asked, so it
    /// arrives after that entry and before any queued later.
    pub queued_after: i64,
}

/// A command's run after a stop keeps it from the request before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    pub number: u64,
    pub requested_at: UnixTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrivesAs {
    New,
    /// It first asked then, of an earlier daemon or on another machine.
    At(UnixTime),
    Again(Arrival),
}

impl ArrivesAs {
    /// One from a clock ahead of this one counts from now.
    fn arrival(self, number: u64, now: UnixTime) -> Arrival {
        let requested_at = match self {
            Self::New => now,
            Self::At(at) => at.min(now),
            Self::Again(arrival) => return arrival,
        };
        Arrival {
            number,
            requested_at,
        }
    }
}

/// The sequence orders the local queue. A fresh UUID distinguishes the
/// same sequence on another machine or after a daemon restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct OneShotNumber {
    sequence: u64,
    uuid: uuid::Uuid,
}

const ONESHOT_PREFIX: &str = "oneshot:";

fn oneshot_id(number: OneShotNumber) -> QueueEntryId {
    format!("{ONESHOT_PREFIX}{}:{}", number.sequence, number.uuid).into()
}

fn oneshot_number(id: &QueueEntryId) -> Option<OneShotNumber> {
    let text = id.as_str().strip_prefix(ONESHOT_PREFIX)?;
    let (sequence, uuid) = text.split_once(':')?;
    Some(OneShotNumber {
        sequence: sequence.parse().ok()?,
        uuid: uuid.parse().ok()?,
    })
}

impl AgentQueue {
    /// Keeps those found cleared before that their pooled starts still wait for
    /// or whose claim reads them.
    pub(crate) fn keep_forge_cleared(&self, waits: &PooledWaits, lookups: &Lookups) {
        let mut cleared = self.forge_cleared.lock().unwrap();
        cleared.retain(|blocker| waits.keeps(blocker));
        let found = (waits.offered.iter())
            .filter(|(_, _, target)| matches!(lookups.get(target), Some(Lookup::Cleared(_))));
        cleared.extend(found.cloned());
    }

    pub(crate) fn forge_cleared(&self, blocker: &PooledTarget) -> bool {
        self.forge_cleared.lock().unwrap().contains(blocker)
    }

    pub fn hold(&self, id: &QueueEntryId) {
        *self.holds.lock().unwrap().entry(id.clone()).or_default() += 1;
    }

    pub fn release(&self, id: &QueueEntryId) {
        let mut holds = self.holds.lock().unwrap();
        if let Some(count) = holds.get_mut(id) {
            *count -= 1;
            if *count == 0 {
                holds.remove(id);
            }
        }
    }

    pub fn held(&self) -> HashSet<QueueEntryId> {
        let mut held: HashSet<QueueEntryId> = self.holds.lock().unwrap().keys().cloned().collect();
        let mut keeps = self.attach_keeps.lock().unwrap();
        let now = Instant::now();
        keeps.retain(|_, since| now.duration_since(*since) < ATTACH_KEEP);
        held.extend(keeps.keys().cloned());
        held
    }

    pub fn await_hub(&self, id: &QueueEntryId) {
        self.hub_waits.lock().unwrap().insert(id.clone());
    }

    /// Ends every wait once this machine `reaches` the hub.
    pub fn hub_waits(&self, reaches: bool) -> HashSet<QueueEntryId> {
        let mut waits = self.hub_waits.lock().unwrap();
        if reaches {
            waits.clear();
        }
        waits.clone()
    }

    pub fn await_place(&self, id: &QueueEntryId, until: Instant) {
        self.place_waits.lock().unwrap().insert(id.clone(), until);
    }

    pub fn place_waits(&self) -> HashSet<QueueEntryId> {
        let mut waits = self.place_waits.lock().unwrap();
        let now = Instant::now();
        waits.retain(|_, until| now < *until);
        waits.keys().cloned().collect()
    }

    pub fn keep_for_attach(&self, id: &QueueEntryId) {
        let mut keeps = self.attach_keeps.lock().unwrap();
        keeps.insert(id.clone(), Instant::now());
    }

    pub fn end_attach_keep(&self, id: &QueueEntryId) {
        self.attach_keeps.lock().unwrap().remove(id);
    }

    pub fn observe_waits(
        &self,
        now: UnixTime,
        reasons: HashMap<QueueEntryId, WaitReason>,
        admitted: &[QueueEntryId],
    ) {
        let mut tallies = self.waits.lock().unwrap();
        *tallies = waits::observed(std::mem::take(&mut tallies), now, reasons, admitted);
    }

    /// The entry's tally stays, so an entry that does not start after all, such
    /// as a launch whose space a move takes, keeps its holds; the next pass
    /// that does not see it wait drops it.
    pub fn holds(&self, id: &QueueEntryId, now: UnixTime) -> Vec<Hold> {
        let tally = self.waits.lock().unwrap().get(id).cloned();
        tally.map_or_else(Vec::new, |tally| tally.holds(now))
    }

    /// No later pass clears them, a held admission's included: work admitted on
    /// an agent's memory claims it no more, so that pass would keep the agent.
    pub fn displace_agents(&self, agents: HashMap<ExecutionId, Vec<QueueEntryId>>) {
        if agents.is_empty() {
            return;
        }
        let mut displaced = self.displaced_agents.lock().unwrap();
        for (agent, claimants) in agents {
            displaced.agents.entry(agent).or_default().push(claimants);
        }
        self.displaced.notify_one();
    }

    pub fn claims_admitted(&self, admitted: &[QueueEntryId]) {
        let mut displaced = self.displaced_agents.lock().unwrap();
        let claimants: HashSet<&QueueEntryId> =
            (displaced.agents.values()).flatten().flatten().collect();
        let granted: Vec<QueueEntryId> = (admitted.iter())
            .filter(|id| claimants.contains(id))
            .cloned()
            .collect();
        displaced.admitted.extend(granted);
    }

    pub fn any_displaced(&self) -> bool {
        !self.displaced_agents.lock().unwrap().agents.is_empty()
    }

    /// They stay until the sweep acknowledges them, so a sweep that fails first
    /// leaves them to the next.
    pub fn displaced_agents(&self) -> Displaced {
        self.displaced_agents.lock().unwrap().clone()
    }

    /// Drops only what the sweep read, `seen`: a later pass may have added
    /// more.
    pub fn acknowledge_displaced(&self, seen: &Displaced) {
        let mut displaced = self.displaced_agents.lock().unwrap();
        for (agent, passes) in &seen.agents {
            if let Some(pending) = displaced.agents.get_mut(agent) {
                pending.drain(..passes.len().min(pending.len()));
            }
        }
        displaced.agents.retain(|_, passes| !passes.is_empty());
        let named: HashSet<QueueEntryId> = (displaced.agents.values())
            .flatten()
            .flatten()
            .cloned()
            .collect();
        (displaced.admitted).retain(|id| !seen.admitted.contains(id) || named.contains(id));
    }

    pub fn agents_displaced(&self) -> Notified<'_> {
        self.displaced.notified()
    }

    pub fn oneshot_lives(&self, id: &QueueEntryId) -> bool {
        let Some(number) = oneshot_number(id) else {
            return false;
        };
        self.oneshots.lock().unwrap().runs.contains_key(&number)
    }

    /// Every process of the agent must have stopped.
    pub fn link_restore(&self, execution: &ExecutionId) -> RestoreLink<'_> {
        self.restore_links
            .lock()
            .unwrap()
            .insert(execution.to_owned(), None);
        self.wake();
        RestoreLink {
            queue: self,
            execution: execution.to_owned(),
        }
    }

    pub fn link_place_restore(&self, execution: &ExecutionId) -> RestoreLink<'_> {
        self.place_links
            .lock()
            .unwrap()
            .insert(execution.to_owned());
        self.link_restore(execution)
    }

    pub fn place_links(&self) -> HashSet<ExecutionId> {
        self.place_links.lock().unwrap().clone()
    }

    pub fn restore_links(&self) -> HashSet<ExecutionId> {
        self.restore_links.lock().unwrap().keys().cloned().collect()
    }

    pub fn grant_restore(&self, execution: &ExecutionId, grant: Grant) {
        if let Some(granted) = self.restore_links.lock().unwrap().get_mut(execution) {
            *granted = Some(grant);
        }
    }

    pub fn revoke_restore(&self, execution: &ExecutionId) {
        if let Some(granted) = self.restore_links.lock().unwrap().get_mut(execution) {
            *granted = None;
        }
    }

    pub fn admit_on_recovery(&self, id: &QueueEntryId, epoch: u64) {
        self.recovery_starts
            .lock()
            .unwrap()
            .insert(id.to_owned(), epoch);
    }

    /// Forgets the epoch as the agent takes the restore over. `None` for an
    /// entry readings did not admit.
    pub fn take_recovery_start(&self, id: &QueueEntryId) -> Option<u64> {
        self.recovery_starts.lock().unwrap().remove(id)
    }

    pub fn restore_grant(&self, execution: &ExecutionId) -> Option<Grant> {
        self.restore_links
            .lock()
            .unwrap()
            .get(execution)
            .copied()
            .flatten()
    }

    /// The request and the admission end with the returned value. Protection
    /// calls `stop` to stop the run; a run it stopped asks again `after_stop`.
    pub fn request_oneshot(
        &self,
        repository: &RepositoryId,
        serving: Serving,
        after_stop: bool,
        stop: impl FnOnce() + Send + Sync + 'static,
    ) -> OneShotAdmission<'_> {
        let review = (Some(serving), OneShotWork::Review);
        self.request(
            repository,
            review,
            (after_stop, ArrivesAs::New),
            move |_: &str| stop(),
        )
    }

    pub fn request_measured(
        &self,
        repository: &RepositoryId,
        serving: Option<Serving>,
        measured: Measured,
        after_stop: bool,
        stop: impl FnOnce(&str) + Send + Sync + 'static,
    ) -> OneShotAdmission<'_> {
        let run = (serving, OneShotWork::Measured(measured));
        self.request(repository, run, (after_stop, ArrivesAs::New), stop)
    }

    pub fn request_arrived(
        &self,
        repository: &RepositoryId,
        serving: Serving,
        measured: Measured,
        (after_stop, arrival): (bool, ArrivesAs),
        stop: impl FnOnce(&str) + Send + Sync + 'static,
    ) -> OneShotAdmission<'_> {
        let run = (Some(serving), OneShotWork::Measured(measured));
        self.request(repository, run, (after_stop, arrival), stop)
    }

    fn request(
        &self,
        repository: &RepositoryId,
        (serving, work): (Option<Serving>, OneShotWork),
        (after_stop, arrives): (bool, ArrivesAs),
        stop: impl FnOnce(&str) + Send + Sync + 'static,
    ) -> OneShotAdmission<'_> {
        let (admitted, waiting) = watch::channel(None);
        let mut oneshots = self.oneshots.lock().unwrap();
        let number = OneShotNumber {
            sequence: oneshots.next,
            uuid: uuid::Uuid::new_v4(),
        };
        oneshots.next += 1;
        let arrival = arrives.arrival(number.sequence, UnixTime::now());
        oneshots.runs.insert(
            number,
            OneShot {
                repository: repository.clone(),
                serving,
                work,
                using: 0,
                processes: None,
                arrival,
                after_stop,
                admitted,
                stop: Some(Box::new(stop)),
                pause: None,
                end: None,
                pause_state: PauseState::Running,
                swapped: 0,
                cached: 0,
                spent: None,
                pauses: Vec::new(),
                stopped_for: None,
                backfilled: false,
                by_hand: false,
                may_use: None,
                jobs: None,
                at_start: None,
                forecast: None,
                interruptions: Interruptions::default(),
                configured_to_pause: true,
                least_predicted: None,
                long_run_reported: false,
                claim: None,
            },
        );
        drop(oneshots);
        self.commands_changed();
        self.wake();
        OneShotAdmission {
            queue: self,
            number,
            admitted: waiting,
        }
    }

    /// Held until the daemon restarts, for a run a stopped daemon left whose
    /// processes could not be proven stopped.
    pub fn hold_oneshot(&self, repository: &RepositoryId) {
        let review = (None, OneShotWork::Review);
        let admission = self.request(repository, review, (false, ArrivesAs::New), |_| {});
        if let Some(run) = self.oneshots.lock().unwrap().runs.get(&admission.number) {
            run.admitted.send_replace(Some(Instant::now()));
        }
        admission.keep();
    }

    pub fn waiting_oneshots(&self) -> Vec<WaitingOneShot> {
        let oneshots = self.oneshots.lock().unwrap();
        let mut waiting: Vec<_> = (oneshots.runs.iter())
            // A paused command resumes only once its reclaim reported.
            .filter(|(_, run)| run.waits() || matches!(run.pause_state, PauseState::Paused { .. }))
            .collect();
        waiting.sort_by_key(|(_, run)| (run.arrival.requested_at, run.arrival.number));
        (waiting.into_iter())
            .map(|(number, run)| WaitingOneShot {
                id: oneshot_id(*number),
                repository: run.repository.clone(),
                serving: run.serving.clone(),
                work: run.work.clone(),
                weight: run.weight(),
                footprint: run.footprint(),
                runs_for: run.runs_for(),
                requested_at: run.arrival.requested_at,
                after_stop: run.after_stop && !run.pause_state.paused(),
                resume: run.pause_state.paused(),
                profile: run.waiting_profile(),
            })
            .collect()
    }

    /// Commands and seed builds take their place in the stop order instead.
    pub fn stop_oneshots(&self, which: OneShotStop) -> usize {
        let mut oneshots = self.oneshots.lock().unwrap();
        let mut stoppable: Vec<&mut OneShot> = oneshots
            .runs
            .values_mut()
            .filter(|run| run.work == OneShotWork::Review)
            .filter(|run| run.admitted.borrow().is_some() && run.stop.is_some())
            .collect();
        if let OneShotStop::Newest = which {
            stoppable.sort_by_key(|run| *run.admitted.borrow());
            stoppable.drain(..stoppable.len().saturating_sub(1));
        }
        for run in &mut stoppable {
            if let Some(stop) = run.stop.take() {
                stop("");
            }
        }
        stoppable.len()
    }

    pub fn admitted_oneshots(&self) -> Vec<AdmittedOneShot> {
        self.oneshots
            .lock()
            .unwrap()
            .runs
            .values()
            .filter_map(|run| {
                Some(AdmittedOneShot {
                    repository: run.repository.clone(),
                    work: run.work.clone(),
                    expected: run.expected(),
                    margin: run.margin(),
                    paused: run.pause_state.paused(),
                    running_for: run.admitted.borrow().as_ref()?.elapsed(),
                    using: run.using,
                })
            })
            .collect()
    }

    pub fn running_measured(&self) -> Vec<RunningMeasured> {
        let mut runs = self.measured_runs();
        self.defer_waiting(&mut runs);
        runs
    }

    fn measured_runs(&self) -> Vec<RunningMeasured> {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.iter())
            .filter(|(_, run)| run.stop.is_some())
            .filter_map(|(number, run)| {
                let OneShotWork::Measured(measured) = &run.work else {
                    return None;
                };
                Some(RunningMeasured {
                    id: oneshot_id(*number),
                    repository: run.repository.clone(),
                    space: run.serving.as_ref().map(|serving| serving.space.clone()),
                    running_for: run.admitted.borrow().as_ref()?.elapsed(),
                    active: run.active()?,
                    runs_for: measured.estimate.and_then(|estimate| estimate.runs_for()),
                    using: run.using,
                    expected: run.expected().unwrap_or(0),
                    margin: run.margin(),
                    swapped: run.swapped,
                    cached: run.cached,
                    pause: run.pause_state,
                    backfilled: run.backfilled,
                    by_hand: run.by_hand,
                    interruptions: run.interruptions,
                    rest: run.rest(),
                })
            })
            .collect()
    }

    pub fn relief(&self, cap: MachineCap) -> Profile {
        (self.running_measured().into_iter())
            .filter(|run| run.pause == PauseState::Running)
            .map(|run| run.capped(cap).relief())
            .fold(Profile::default(), |sum, relief| sum.plus(&relief))
    }

    pub fn mark_backfilled(&self, passed: &[QueueEntryId]) {
        let mut oneshots = self.oneshots.lock().unwrap();
        for number in passed.iter().filter_map(oneshot_number) {
            if let Some(run) = oneshots.runs.get_mut(&number) {
                run.backfilled = true;
            }
        }
    }

    /// The run's record counts the bytes as the estimate it was admitted at.
    pub fn limit_to_room(&self, may_use: &[(QueueEntryId, u64)]) {
        let mut oneshots = self.oneshots.lock().unwrap();
        for (id, bytes) in may_use {
            let run = oneshot_number(id).and_then(|number| oneshots.runs.get_mut(&number));
            if let Some(run) = run {
                run.may_use = Some(*bytes);
            }
        }
    }

    pub fn admit_jobs(&self, granted: impl IntoIterator<Item = (QueueEntryId, AdmittedJob)>) {
        self.job_admissions.lock().unwrap().extend(granted);
    }

    pub fn take_admitted_job(&self, entry: &QueueEntryId) -> Option<AdmittedJob> {
        self.job_admissions.lock().unwrap().remove(entry)
    }

    /// Returns whether it waited. A paused command is cancelled too, and runs
    /// no more.
    pub fn cancel_waiting(&self, id: &QueueEntryId, reason: &str) -> bool {
        let Some(number) = oneshot_number(id) else {
            return false;
        };
        let mut oneshots = self.oneshots.lock().unwrap();
        let Some(run) = oneshots.runs.get_mut(&number) else {
            return false;
        };
        if let (true, Some(pause)) = (run.pause_state.paused(), &run.pause) {
            pause(Pausing::Cancel(reason.to_owned()));
            run.end_pause();
            run.stop = None;
            return true;
        }
        let stop = Some(run)
            .filter(|run| run.waits())
            .and_then(|run| run.stop.take());
        drop(oneshots);
        stop.map(|stop| stop(reason)).is_some()
    }

    pub fn watch_waiting_commands(&self) -> watch::Receiver<u64> {
        self.commands.subscribe()
    }

    fn commands_changed(&self) {
        self.commands.send_modify(|count| *count += 1);
    }

    pub fn waiting_command_spaces(&self) -> HashSet<SpaceId> {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.values())
            .filter(|run| matches!(run.work, OneShotWork::Measured(_)) && run.waits())
            .filter_map(|run| Some(run.serving.as_ref()?.space.clone()))
            .collect()
    }

    pub fn cancel_waiting_in(&self, space: &SpaceId, reason: &str) -> usize {
        let stops: Vec<StopRun> = {
            let mut oneshots = self.oneshots.lock().unwrap();
            (oneshots.runs.values_mut())
                .filter(|run| matches!(run.work, OneShotWork::Measured(_)) && run.waits())
                .filter(|run| {
                    run.serving
                        .as_ref()
                        .is_some_and(|serving| serving.space == *space)
                })
                .filter_map(|run| run.stop.take())
                .collect()
        };
        let cancelled = stops.len();
        for stop in stops {
            stop(reason);
        }
        cancelled
    }

    pub fn end_waiting_commands(
        &self,
        ends: impl Fn(&SpaceId) -> bool,
        cause: &EndCause,
    ) -> Vec<Ending> {
        let ending: Vec<EndRun> = {
            let mut oneshots = self.oneshots.lock().unwrap();
            (oneshots.runs.values_mut())
                .filter(|run| run.waits())
                .filter(|run| (run.serving.as_ref()).is_some_and(|serving| ends(&serving.space)))
                .filter_map(|run| {
                    let end = run.end.take()?;
                    run.stop = None;
                    Some(end)
                })
                .collect()
        };
        ending.into_iter().map(|end| end(cause)).collect()
    }

    pub fn measured_processes(&self, id: &QueueEntryId) -> Option<RunProcesses> {
        let number = oneshot_number(id)?;
        let oneshots = self.oneshots.lock().unwrap();
        oneshots.runs.get(&number)?.processes.clone()
    }

    pub fn measured_using(&self, id: &QueueEntryId) -> Option<u64> {
        let number = oneshot_number(id)?;
        let oneshots = self.oneshots.lock().unwrap();
        let run = oneshots.runs.get(&number)?;
        run.admitted.borrow().is_some().then_some(run.using)
    }

    pub fn measured_hold(&self, id: &QueueEntryId) -> Option<CommandHold> {
        let number = oneshot_number(id)?;
        let oneshots = self.oneshots.lock().unwrap();
        let run = oneshots.runs.get(&number)?;
        let resident = match run.pause_state.paused() {
            true => run.using,
            false => run.using.saturating_sub(run.swapped),
        };
        let hold = CommandHold {
            resident,
            pausable: run.pausable(),
        };
        run.admitted.borrow().is_some().then_some(hold)
    }

    pub fn stop_for_disk_space(&self) {
        self.disk_emergency.store(true, Ordering::SeqCst);
        let stops: Vec<_> = self
            .oneshots
            .lock()
            .unwrap()
            .runs
            .values_mut()
            .filter(|run| run.admitted.borrow().is_some())
            .filter(|run| {
                matches!(
                    run.work,
                    OneShotWork::Review
                        | OneShotWork::Measured(Measured {
                            kind: MeasuredKind::SeedBuild { .. },
                            ..
                        })
                )
            })
            .filter_map(|run| run.stop.take())
            .collect();
        for stop in stops {
            stop("critical disk space");
        }
    }

    pub fn signal_disk_stop(&self, protection: crate::model::Protection) {
        self.disk_stop.send_if_modified(|stop| {
            if stop.is_some() {
                return false;
            }
            *stop = Some(protection);
            true
        });
    }

    /// The disk signal stops every running agent without a record.
    pub(crate) fn signals_disk_stop(&self, protection: &crate::model::Protection) -> bool {
        matches!(
            protection.cause,
            shoal_protocol::agent_ends::EndCause::DiskSpace { .. }
        ) && self.disk_stop.borrow().is_some()
    }

    pub(crate) fn disk_stops(&self) -> watch::Receiver<Option<crate::model::Protection>> {
        let mut receiver = self.disk_stop.subscribe();
        receiver.mark_changed();
        receiver
    }

    pub fn end_disk_emergency(&self) {
        self.disk_stop
            .send_if_modified(|stop| stop.take().is_some());
        if self.disk_emergency.swap(false, Ordering::SeqCst) {
            self.wake();
        }
    }

    pub(crate) fn disk_emergency(&self) -> bool {
        self.disk_emergency.load(Ordering::SeqCst)
    }

    pub fn stop_measured(&self, id: &QueueEntryId, cause: CommandStop, reason: &str) -> bool {
        let Some(number) = oneshot_number(id) else {
            return false;
        };
        let stop = (self.oneshots.lock().unwrap().runs.get_mut(&number))
            .filter(|run| run.admitted.borrow().is_some())
            .and_then(|run| run.take_stop(cause));
        stop.map(|stop| stop(reason)).is_some()
    }

    pub fn admit_oneshot(&self, id: &QueueEntryId) -> Option<bool> {
        self.admit_oneshot_as(id, false)
    }

    /// It keeps its memory from higher-ranked work.
    pub fn start_oneshot(&self, id: &QueueEntryId) -> Option<bool> {
        self.admit_oneshot_as(id, true)
    }

    fn admit_oneshot_as(&self, id: &QueueEntryId, by_hand: bool) -> Option<bool> {
        let number = oneshot_number(id)?;
        let mut oneshots = self.oneshots.lock().unwrap();
        if self.disk_emergency.load(Ordering::SeqCst) {
            return Some(false);
        }
        let Some(run) =
            (oneshots.runs.get_mut(&number)).filter(|run| run.waits() || run.pause_state.paused())
        else {
            return Some(false);
        };
        run.by_hand |= by_hand;
        match (run.pause_state.paused(), &run.pause) {
            (true, Some(pause)) => {
                pause(Pausing::Resume);
                run.end_pause();
            }
            _ => drop(run.admitted.send_replace(Some(Instant::now()))),
        }
        drop(oneshots);
        self.commands_changed();
        Some(true)
    }

    pub fn pause_measured(&self, id: &QueueEntryId, reason: &str) -> bool {
        let Some(number) = oneshot_number(id) else {
            return false;
        };
        let mut oneshots = self.oneshots.lock().unwrap();
        let Some(run) = (oneshots.runs.get_mut(&number)).filter(|run| run.pausable()) else {
            return false;
        };
        let Some(pause) = &run.pause else {
            return false;
        };
        pause(Pausing::Pause(reason.to_owned()));
        run.pause_state = PauseState::Reclaiming {
            since: Instant::now(),
        };
        true
    }

    pub fn long_pauses(&self, now: Instant) -> LongPauses {
        let oneshots = self.oneshots.lock().unwrap();
        let paused: Vec<_> = (oneshots.runs.iter())
            .filter_map(|(number, run)| {
                let limit = run.pause_limit().unwrap_or(Duration::ZERO);
                Some((*number, run.pause_state.since()?, limit))
            })
            .collect();
        LongPauses(expired_pauses(&paused, now))
    }

    /// A paused command may hold what the work it gave way to waits for, such
    /// as a file lock, which only its stop frees.
    pub fn end_pauses(&self, pauses: LongPauses, reason: &str) -> Vec<QueueEntryId> {
        let stops: Vec<(QueueEntryId, StopRun)> = {
            let mut oneshots = self.oneshots.lock().unwrap();
            (pauses.0.into_iter())
                .filter_map(|number| {
                    let run =
                        (oneshots.runs.get_mut(&number)).filter(|run| run.pause_state.paused())?;
                    Some((oneshot_id(number), run.take_stop(CommandStop::LongPause)?))
                })
                .collect()
        };
        (stops.into_iter())
            .map(|(id, stop)| {
                stop(reason);
                id
            })
            .collect()
    }

    pub fn any_paused(&self) -> bool {
        (self.oneshots.lock().unwrap().runs.values()).any(|run| run.pause_state.paused())
    }

    /// It waits for their resume rather than counting as memory in use.
    pub fn paused_swap(&self) -> u64 {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.values())
            .filter(|run| run.pause_state.paused())
            .map(|run| run.swapped)
            .fold(0, u64::saturating_add)
    }

    /// The caller holds the queue's gate.
    pub(crate) fn set_suspended(&self, suspended: bool) {
        self.suspended.store(suspended, Ordering::SeqCst);
        if !suspended {
            self.wake();
        }
    }

    pub fn suspended(&self) -> bool {
        self.suspended.load(Ordering::SeqCst)
    }

    /// Never waits for the admission gate, which a start may hold for longer
    /// than the platform waits for a sleep: an admission pass already past its
    /// check finishes, and the next one admits nothing.
    pub fn sleep(&self, asleep: bool) {
        self.asleep.store(asleep, Ordering::SeqCst);
        if !asleep {
            self.wake();
        }
    }

    pub fn away(&self, away: bool) {
        let was = self.away.swap(away, Ordering::SeqCst);
        if was && !away {
            self.wake();
        }
    }

    pub fn held_away(&self) -> bool {
        self.away.load(Ordering::SeqCst)
    }

    pub fn pause(&self, since: Option<UnixTime>) {
        let was = std::mem::replace(&mut *self.paused.lock().unwrap(), since);
        if was.is_some() && since.is_none() {
            self.wake();
        }
    }

    pub fn paused_since(&self) -> Option<UnixTime> {
        *self.paused.lock().unwrap()
    }

    pub fn holds_admission(&self) -> bool {
        self.suspended()
            || self.disk_emergency()
            || self.asleep.load(Ordering::SeqCst)
            || self.held_away()
            || self.paused_since().is_some()
    }

    pub fn wake(&self) {
        self.wake.notify_one();
    }

    pub(super) fn wake_at_patience_end(&self, at: Option<UnixTime>) {
        *self.patience_ends.lock().unwrap() = at;
    }

    pub async fn woken(&self) {
        let patience_ends = *self.patience_ends.lock().unwrap();
        let Some(at) = patience_ends else {
            return self.wake.notified().await;
        };
        tokio::select! {
            () = self.wake.notified() => {}
            () = tokio::time::sleep(at.duration_since(UnixTime::now())) => {
                self.patience_ends.lock().unwrap().take();
            }
        }
    }
}

pub struct OneShotAdmission<'a> {
    queue: &'a AgentQueue,
    number: OneShotNumber,
    admitted: watch::Receiver<Option<Instant>>,
}

impl OneShotAdmission<'_> {
    pub async fn admitted(&mut self) {
        // The sender lives as long as this request.
        let _ = self.admitted.wait_for(Option::is_some).await;
    }

    pub fn id(&self) -> QueueEntryId {
        oneshot_id(self.number)
    }

    pub fn kept(&self) -> Admitted {
        let oneshots = self.queue.oneshots.lock().unwrap();
        (oneshots.runs.get(&self.number)).map_or_else(Admitted::default, OneShot::kept)
    }

    /// Only for a run that needs no exclusive cache.
    #[cfg(test)]
    pub(crate) fn admit_now(&self) {
        self.queue.start_oneshot(&self.id());
    }

    pub fn admit_running(&self) {
        self.queue.admit_oneshot(&self.id());
    }

    pub fn runs_as(&self, processes: Option<RunProcesses>) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.processes = processes;
        }
    }

    /// `swapped` bytes of `memory` are those its reading does not show in RAM.
    pub fn using(&self, memory: u64, swapped: u64) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.using = memory;
            run.swapped = swapped;
        }
    }

    pub fn caching(&self, cached: u64) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.cached = cached;
        }
    }

    /// The pause freed what it could. The readings count together with the end
    /// of the reclaim.
    pub fn reclaimed(&self, memory: u64, swapped: u64) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        let paused = (oneshots.runs.get_mut(&self.number)).filter(|run| run.pause_state.paused());
        if let Some(run) = paused {
            run.using = memory;
            run.swapped = swapped;
            run.pause_state = run.pause_state.reclaimed();
        }
    }

    /// Its active page cache outlasts the stop.
    pub fn frees_by_stopping(&self) -> u64 {
        let oneshots = self.queue.oneshots.lock().unwrap();
        (oneshots.runs.get(&self.number)).map_or(0, |run| {
            let swapped = match run.pause_state.paused() {
                true => 0,
                false => run.swapped,
            };
            (run.using.saturating_sub(swapped)).saturating_sub(run.cached)
        })
    }

    pub fn ends_with(&self, end: impl FnOnce(&EndCause) -> Ending + Send + Sync + 'static) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.end = Some(Box::new(end));
        }
    }

    pub fn pauses_with(&self, pause: impl Fn(Pausing) + Send + Sync + 'static) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.pause = Some(Box::new(pause));
        }
    }

    /// Its processes may still be running. Protection no longer picks it, as
    /// nothing stops it.
    pub fn keep(self) {
        if let Some(run) = self
            .queue
            .oneshots
            .lock()
            .unwrap()
            .runs
            .get_mut(&self.number)
        {
            run.stop = None;
        }
        std::mem::forget(self);
    }
}

impl Drop for OneShotAdmission<'_> {
    fn drop(&mut self) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        let ended = oneshots.runs.remove(&self.number);
        if let Some(run) = &ended {
            oneshots.arrivals.keep(run, Instant::now());
        }
        drop(oneshots);
        self.queue.end_claims(ended.and_then(|run| run.claim));
        (self.queue).forget_command_waits(&oneshot_id(self.number));
        self.queue.commands_changed();
        self.queue.wake();
    }
}

/// Admission hands the wrapper its restore through it, while it lives.
pub struct RestoreLink<'a> {
    queue: &'a AgentQueue,
    execution: ExecutionId,
}

impl RestoreLink<'_> {
    pub fn execution(&self) -> &ExecutionId {
        &self.execution
    }
}

impl Drop for RestoreLink<'_> {
    fn drop(&mut self) {
        self.queue
            .restore_links
            .lock()
            .unwrap()
            .remove(&self.execution);
        self.queue
            .place_links
            .lock()
            .unwrap()
            .remove(&self.execution);
    }
}

mod arrivals;
mod claims;
mod command_waits;
mod forecasts;
mod jobs;
mod long_runs;
mod overlap;
mod overruns;
mod pause_yields;
mod running;
pub use arrivals::Place;
pub use command_waits::AdmittedCommand;
pub use jobs::{JobRun, JobserverKnown};
pub use long_runs::LongRun;
pub use overruns::{Passed, Weighed, job_ending};
pub use running::{Counting, RunningOneShot};
#[cfg(test)]
mod tests;
