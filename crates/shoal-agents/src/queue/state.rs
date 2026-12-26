//! What the daemon keeps in memory about the agent queue.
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

/// How long a waiting chat launch stays out of admission for the caller
/// that records its chat, should the caller never attach it.
const ATTACH_KEEP: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct AgentQueue {
    /// Open holds per starting queue entry.
    holds: StdMutex<HashMap<QueueEntryId, usize>>,
    /// Waiting chat launches kept out of admission until their caller
    /// attaches the chat it records, with since when.
    attach_keeps: StdMutex<HashMap<QueueEntryId, Instant>>,
    /// Executions whose wrapper waits over its link to restore its stopped
    /// agent, every process of which has stopped, with what admitted the
    /// restore once admission did.
    restore_links: StdMutex<HashMap<ExecutionId, Option<Grant>>>,
    /// Those of `restore_links` that a place a terminal restored holds
    /// rather than a wrapper.
    place_links: StdMutex<HashSet<ExecutionId>>,
    /// The recovery epoch whose healthy readings admitted each starting
    /// restore the daemon starts, which its agent checks as it takes over.
    recovery_starts: StdMutex<HashMap<QueueEntryId, u64>>,
    /// One-shot runs by request number, so the oldest comes first.
    oneshots: StdMutex<OneShots>,
    /// Advances each time a command may start or stop waiting.
    commands: watch::Sender<u64>,
    /// The jobservers of running CI jobs, by the space each runs in.
    job_jobservers: StdMutex<HashMap<SpaceId, jobs::RunJobs>>,
    /// What admission let each granted CI job start with, by its entry,
    /// until its runner claims it.
    job_admissions: StdMutex<HashMap<QueueEntryId, AdmittedJob>>,
    /// What each waiting entry waited for at the last admission pass.
    entry_waits: StdMutex<EntryWaits>,
    /// What held back each waiting entry over the passes it waited
    /// through, which its record keeps once it starts.
    waits: StdMutex<HashMap<QueueEntryId, Tally>>,
    /// Restores whose last start failed because this machine did not reach
    /// the hub, which wait until it does.
    hub_waits: StdMutex<HashSet<QueueEntryId>>,
    /// Restores that wait until each instant for the place their agent ran
    /// in, which a terminal restores, to carry them out.
    place_waits: StdMutex<HashMap<QueueEntryId, Instant>>,
    /// The idle agents admission passes found outside the target set,
    /// which the idle sweep has yet to acknowledge.
    displaced_agents: StdMutex<Displaced>,
    /// Wakes the idle sweep once a pass displaced an agent.
    displaced: Notify,
    wake: Notify,
    /// When the first patience of the waiting work ends, as the latest
    /// admission pass found it.
    patience_ends: StdMutex<Option<UnixTime>>,
    /// Admission waits while the system shuts down.
    suspended: AtomicBool,
    /// Admission waits while the machine sleeps, from its announcement
    /// until it fully wakes, so a dark wake starts nothing.
    asleep: AtomicBool,
    disk_emergency: AtomicBool,
    disk_stop: watch::Sender<Option<crate::model::Protection>>,
    /// Admission waits while the user is away from a machine whose
    /// `keep_awake` admits nothing new then.
    away: AtomicBool,
    /// Since when the user paused the machine, while admission waits for
    /// `shoal unpause`.
    paused: StdMutex<Option<UnixTime>>,
    warned: AtomicBool,
    /// How the latest admission pass counted builds, by which `shoal
    /// queue` lists what each running build reserves as admission does.
    counting: StdMutex<running::Counting>,
    /// The issues, PRs and CI runs that pooled starts wait for that this
    /// machine's forge lookups found cleared, for each start that waited
    /// for them then. No record keeps a pooled start's blockers here to
    /// forget, and a start claimed since waits for them no longer.
    forge_cleared: StdMutex<HashSet<PooledTarget>>,
    /// What the latest admission pass found of the running work that is no
    /// command or seed build, which protection's thread weighs.
    passed: StdMutex<overruns::Passed>,
    /// What this machine's pauses freed, by which it offers pauses.
    pause_yields: StdMutex<pause_yields::PauseYields>,
    /// The waits the detectors found between admitted commands.
    command_waits: StdMutex<shoal_schedule::dependencies::Graph>,
    /// Held from the claim of a run's exclusive caches to its admission.
    pub(super) claiming: tokio::sync::Mutex<()>,
    /// The claims of ended runs, which the next pass releases.
    ended_claims: StdMutex<Vec<CacheClaimId>>,
}

/// A forge blocker of the pooled start that the hub offers as an entry.
pub type PooledTarget = (QueueEntryId, u64, Target);

/// What the pooled starts wait for on the forge: the forge blockers of
/// those the hub offers this machine, and the starts it bid for that it has
/// not recorded yet, whose claim reads what was found cleared for them.
#[derive(Debug, Default)]
pub struct PooledWaits {
    pub offered: HashSet<PooledTarget>,
    pub claiming: HashSet<QueueEntryId>,
}

impl PooledWaits {
    /// The items a lookup checks.
    pub fn targets(&self) -> impl Iterator<Item = &Target> {
        self.offered.iter().map(|(_, _, target)| target)
    }

    /// Whether a start still waits on `blocker`, or its claim reads it.
    fn keeps(&self, blocker: &PooledTarget) -> bool {
        self.offered.contains(blocker) || self.claiming.contains(&blocker.0)
    }
}

#[derive(Default)]
struct OneShots {
    next: u64,
    runs: BTreeMap<u64, OneShot>,
    /// Where the commands' ended runs arrived, for the runs after them.
    arrivals: arrivals::KeptArrivals,
}

/// A one-shot run's request for admission in `repository`, for the work it
/// serves; it holds no heavy slot, but its memory counts.
struct OneShot {
    repository: RepositoryId,
    serving: Option<Serving>,
    work: OneShotWork,
    /// The memory, in bytes, it holds now, as its last report said.
    using: u64,
    /// Its processes, once it said where they run.
    processes: Option<RunProcesses>,
    arrival: Arrival,
    /// Whether protection stopped its earlier run, so it waits for healthy
    /// readings as a stopped agent's restore does.
    after_stop: bool,
    /// When admission let it start, which it holds until it ends.
    admitted: watch::Sender<Option<Instant>>,
    /// Stops the run for protection, which names why, until it is used or
    /// the run cannot be stopped.
    stop: Option<StopRun>,
    /// Pauses the run for higher-ranked work and resumes it; none for a
    /// run that cannot pause, such as a seed build.
    pause: Option<PauseRun>,
    /// Ends the waiting command for a stop of its space, which names the
    /// cause, until it is used; none for a run that no such stop ends.
    end: Option<EndRun>,
    /// Where it stands toward a pause for higher-ranked work.
    pause_state: PauseState,
    /// What it holds in swap, which `using` counts while it runs and
    /// leaves out while it is paused; all of `using` where a process tree's
    /// sum reads it, which shows none of it in RAM.
    swapped: u64,
    /// What of `using` is active page cache, which outlasts it.
    cached: u64,
    /// The CPU time it spent, as its last report said.
    spent: Option<Spent>,
    /// How long each of its ended pauses lasted.
    pauses: Vec<Duration>,
    /// What Shoal stopped it for, once it did.
    stopped_for: Option<CommandStop>,
    /// Whether admission let it pass the booking of a build ranked above
    /// it, as predicted to end first.
    backfilled: bool,
    /// Whether `shoal queue start` or `--now` started it, whatever the
    /// limits, so it gives no memory back to higher-ranked work.
    by_hand: bool,
    /// The bytes an idle machine let it use as its margin gave way to
    /// memory outside Shoal, none where its whole estimate fit.
    may_use: Option<u64>,
    jobs: Option<jobs::RunJobs>,
    at_start: Option<jobs::AtStart>,
    /// Its curve so far, matched against its key's earlier runs; none for
    /// a run whose key has too few, or whose start the daemon missed
    /// without a curve from its wrapper.
    forecast: Option<Forecast>,
    /// The least its prediction counted it at so far.
    least_predicted: Option<Predicted>,
    /// What stopping or pausing it costs, as its key's runs show.
    interruptions: Interruptions,
    /// Whether its configuration lets it pause at all.
    configured_to_pause: bool,
    /// Whether its space's agent heard that it runs long.
    long_run_reported: bool,
    /// What it holds exclusive caches by, once admission claimed them.
    claim: Option<CacheClaimId>,
}

/// What admission kept of a one-shot run, which the run's record keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Admitted {
    /// The bytes admission counted a command or seed build at: its
    /// estimate, or what an idle machine let it use as its margin gave way.
    pub estimate: Option<u64>,
    /// How long each of its pauses for higher-ranked work lasted.
    pub pauses: Vec<Duration>,
    /// What Shoal stopped it for, once it did.
    pub stop: Option<CommandStop>,
    /// The least its prediction counted it at, none where nothing
    /// predicted it.
    pub predicted: Option<Predicted>,
    /// What its key's runs say of its jobs, where it runs under a
    /// jobserver.
    pub per_job: Option<PerJob>,
    /// Whether it runs again after Shoal stopped the run before it.
    pub after_stop: bool,
    /// The most bytes it used beyond what its prediction said it needed,
    /// none where nothing predicted it.
    pub shortfall: Option<u64>,
    /// Its execution, where it is a `shoal run` command's that said so.
    pub execution: Option<ExecutionId>,
}

impl Admitted {
    /// What admission counted it at for the most jobs it ran, `jobs`: by
    /// those jobs where its key's runs make a model, else `estimate`.
    pub fn estimate_at(&self, jobs: Option<u32>) -> Option<u64> {
        let counted = (self.per_job.zip(jobs)).and_then(|(per_job, jobs)| per_job.counted(jobs));
        counted.or(self.estimate)
    }
}

/// Where an admitted command stands toward a pause for higher-ranked work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PauseState {
    #[default]
    Running,
    /// Paused at `since`, until its wrapper reports that the pause's
    /// reclaim ended: it neither resumes nor gives more back meanwhile.
    Reclaiming { since: Instant },
    /// Paused at `since`, its memory in swap, waiting to resume.
    Paused { since: Instant },
}

impl PauseState {
    pub fn paused(self) -> bool {
        self != Self::Running
    }

    /// When it paused, while it is.
    fn since(self) -> Option<Instant> {
        match self {
            Self::Running => None,
            Self::Reclaiming { since } | Self::Paused { since } => Some(since),
        }
    }

    /// The state once the pause's reclaim reported.
    fn reclaimed(self) -> Self {
        match self {
            Self::Reclaiming { since } => Self::Paused { since },
            other => other,
        }
    }
}

impl OneShot {
    /// End its pause, keeping how long it lasted.
    fn end_pause(&mut self) {
        if let Some(since) = self.pause_state.since() {
            self.pauses.push(since.elapsed());
        }
        self.pause_state = PauseState::Running;
        // A rate from before the pause would count the time it was frozen.
        self.spent = None;
    }

    /// Take its stop for `cause`, for the caller to call once the lock is
    /// released.
    fn take_stop(&mut self, cause: CommandStop) -> Option<StopRun> {
        let stop = self.stop.take()?;
        self.stopped_for = Some(cause);
        Some(stop)
    }

    /// What admission kept of its run.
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

    /// How long it has run of its own time since admission let it start,
    /// its pauses left out; none before.
    fn active(&self) -> Option<Duration> {
        self.active_at(Instant::now())
    }

    /// How long it has run of its own time at `now`, as [`Self::active`].
    fn active_at(&self, now: Instant) -> Option<Duration> {
        let admitted = now.saturating_duration_since((*self.admitted.borrow())?);
        let pausing = (self.pause_state.since()).map(|since| now.saturating_duration_since(since));
        let paused = self.pauses.iter().chain(&pausing).sum::<Duration>();
        Some(admitted.saturating_sub(paused))
    }

    /// How long a command or seed build is expected to take, none while
    /// that is unknown; a paused one, what it has left of that, none once
    /// it ran past that.
    fn runs_for(&self) -> Option<Duration> {
        let OneShotWork::Measured(measured) = &self.work else {
            return None;
        };
        let runs_for = measured.estimate?.runs_for();
        super::timeline::remaining(runs_for, self.active().unwrap_or_default())
    }

    /// Whether higher-ranked work may pause it now: it runs on its
    /// admission, unpaused, its wrapper takes pauses, and its key's runs
    /// survive them.
    fn pausable(&self) -> bool {
        self.admitted.borrow().is_some()
            && self.stop.is_some()
            && self.pause.is_some()
            && !self.pause_state.paused()
            && self.pause_limit().is_some()
    }

    /// How long a pause of it may last, none where it never pauses.
    fn pause_limit(&self) -> Option<Duration> {
        let limit = self.interruptions.pause_limit(PAUSE_LIMIT);
        limit.filter(|_| self.configured_to_pause)
    }

    /// Whether it still waits for admission. Cancelling a waiting run takes
    /// its stop, which keeps admission from starting it before its
    /// connection learns of the cancel.
    fn waits(&self) -> bool {
        self.admitted.borrow().is_none() && self.stop.is_some()
    }

    /// What admission weighs it at: a command or seed build at what it is
    /// expected to use, none while that is unknown, and a paused command
    /// at what it has yet to use beyond what it holds in RAM, and at least
    /// what it holds in swap, which its resume brings back.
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

    /// All a command or seed build uses once it runs: what it is expected
    /// to use, by its jobs where it runs under a jobserver, with the central
    /// prediction its margin gives way to; none while that is unknown, and
    /// a paused command at least what it holds in RAM and in swap.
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

/// The idle agents admission passes displaced, which the idle sweep puts
/// to sleep.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Displaced {
    /// Each agent, with the entries of a higher band whose claims displaced
    /// it, one list per pass.
    pub agents: HashMap<ExecutionId, Vec<Vec<QueueEntryId>>>,
    /// Those entries that admission granted since, which never claim
    /// again, so each holds the displacements it was among.
    pub admitted: HashSet<QueueEntryId>,
}

/// The paused commands, by request number, whose pause lasted its limit.
#[derive(Debug, PartialEq, Eq)]
pub struct LongPauses(Vec<u64>);

/// Of the `paused` runs, by request number, when each paused and how long
/// its pause may last, those whose pause has lasted that at `now`.
fn expired_pauses(paused: &[(u64, Instant, Duration)], now: Instant) -> Vec<u64> {
    (paused.iter())
        .filter(|(_, since, limit)| now.saturating_duration_since(*since) >= *limit)
        .map(|(number, ..)| *number)
        .collect()
}

/// What pauses a command for higher-ranked work, or resumes it.
type PauseRun = Box<dyn Fn(Pausing) + Send + Sync>;

/// A pause of a command for higher-ranked work, which names why, or its
/// resume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pausing {
    Pause(String),
    Resume,
    /// The paused command is cancelled for the reason, and runs no more.
    Cancel(String),
}

/// What a one-shot run runs, which decides how admission weighs it and
/// where protection stops it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "a queue holds a few one-shot runs"
)]
pub enum OneShotWork {
    /// A review's agent, which counts as an agent's start and goes first
    /// under load, since it starts over at no loss.
    Review,
    /// A command or seed build, which counts at its expected memory and
    /// goes after CI jobs under load.
    Measured(Measured),
}

/// A command or seed build, expected to use what `estimate` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    pub kind: MeasuredKind,
    /// None while its estimate is unknown.
    pub estimate: Option<Estimate>,
    pub per_job: Option<PerJob>,
    pub needs: CacheNeeds,
    /// The exclusive caches it claims as it is admitted.
    pub exclusive: Vec<Need<String>>,
}

impl Measured {
    /// The bytes it is expected to use, none while its estimate is
    /// unknown.
    pub fn expected(&self) -> Option<u64> {
        self.estimate.map(|estimate| estimate.memory)
    }

    /// The bytes its estimate adds for how far its predictions miss.
    pub fn margin(&self) -> u64 {
        let margin = self.estimate.and_then(|estimate| estimate.margin);
        margin.map_or(0, |margin| margin.memory)
    }
}

/// What a measured run is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeasuredKind {
    /// A `shoal run` command, by the key its runs are kept under.
    Command(CommandKey),
    /// The warming of a cache, whose entry names the task space recorded
    /// for it.
    SeedBuild { space: SpaceId, cache: String },
}

/// Where a command's or seed build's processes run, which take its place
/// in the kernel's OOM scores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunProcesses {
    /// A `shoal run` command's, which carry its execution's marker.
    Execution(ExecutionId),
    /// The process group of a seed build's step.
    Group(u32),
}

/// An admitted command or seed build, as protection weighs its stop.
pub struct RunningMeasured {
    /// Its queue ID while it waited, by which protection stops it.
    pub id: QueueEntryId,
    pub repository: RepositoryId,
    /// The space whose work it serves; none for a seed build.
    pub space: Option<SpaceId>,
    /// How long it has run.
    pub running_for: Duration,
    /// How long it has run of its own time, its pauses left out.
    pub active: Duration,
    /// How long it is expected to take, none while that is unknown.
    pub runs_for: Option<Duration>,
    /// The memory, in bytes, it holds now.
    pub using: u64,
    /// The memory, in bytes, it is expected to use.
    pub expected: u64,
    /// What its estimate adds for how far its predictions miss, in bytes.
    pub margin: u64,
    /// The memory, in bytes, of what it holds that its reading does not
    /// show in RAM: what it holds in swap, or all of it where a process
    /// tree's sum reads it.
    pub swapped: u64,
    /// The memory, in bytes, of its active page cache, which outlasts it:
    /// its end frees none of it.
    pub cached: u64,
    /// Where it stands toward a pause for higher-ranked work.
    pub pause: PauseState,
    /// Whether it passed the booking of a build ranked above it, as
    /// predicted to end first.
    pub backfilled: bool,
    /// Whether `shoal queue start` or `--now` started it.
    pub by_hand: bool,
    /// What stopping or pausing it costs, as its key's runs show.
    pub interruptions: Interruptions,
    /// What it is predicted to hold in each step from now, its margin
    /// included, where its curve matches earlier runs of its key.
    pub rest: Option<Profile>,
}

/// A running command or seed build as admission predicts what it holds.
pub struct PredictedRun<'a> {
    /// What admission counts it at.
    pub counted: u64,
    /// The memory, in bytes, it holds now.
    pub using: u64,
    /// The bytes it keeps until it ends whatever its rest predicts: its
    /// margin, and what its end leaves in RAM.
    pub kept: u64,
    /// What it is predicted to hold in each step from now, its margin
    /// included, where its curve matches earlier runs of its key.
    pub rest: Option<&'a Profile>,
}

impl PredictedRun<'_> {
    /// What it is predicted to hold in each step from now: its predicted
    /// rest, never above what it counts at, below what it holds now in the
    /// first step, or below what it keeps until it ends; else what it
    /// counts at throughout.
    pub fn usage(&self) -> Profile {
        let Some(rest) = self.rest else {
            return Profile::flat(self.counted);
        };
        let kept = self.kept.min(self.counted);
        (rest.capped(self.counted).at_least(kept)).holding_now(self.using)
    }

    /// What its predicted rest leaves beyond what it counts at, in each step
    /// from now.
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

    /// Let its demand beyond what it holds now wait `by`, as a command
    /// blocked on another's lock grows only once that one ends.
    fn defer(&mut self, by: Duration) {
        let rest = (self.rest.take()).unwrap_or_else(|| Profile::flat(self.counted()));
        self.rest = Some(rest.deferred(by, self.using));
    }

    /// What admission counts it at: what it is expected to use, or holds
    /// where that is more.
    fn counted(&self) -> u64 {
        self.expected.max(self.using)
    }

    /// The run as admission counts it under `cap`.
    pub fn capped(self, cap: MachineCap) -> Self {
        let (expected, margin) = cap.split((self.expected, self.margin));
        Self {
            expected,
            margin,
            ..self
        }
    }
}

/// An admitted one-shot run, as measured memory counts it.
pub struct AdmittedOneShot {
    pub repository: RepositoryId,
    pub work: OneShotWork,
    pub expected: Option<u64>,
    /// What `expected` adds for how far its predictions miss.
    pub margin: u64,
    /// How long it has run.
    pub running_for: Duration,
    pub using: u64,
    /// Whether higher-ranked work paused it.
    pub paused: bool,
}

/// What stops a one-shot run, given why.
type StopRun = Box<dyn FnOnce(&str) + Send + Sync>;

/// What ends a waiting command for a stop of its space, given the stop's
/// cause.
type EndRun = Box<dyn FnOnce(&EndCause) -> Ending + Send + Sync>;

/// A waiting command's end, which closes once the command was kept for
/// `shoal resume` or hung up first.
pub type Ending = oneshot::Receiver<()>;

/// Which admitted one-shot runs protection stops.
pub enum OneShotStop {
    /// The run that started last.
    Newest,
    All,
}

/// A one-shot request waiting for admission.
pub struct WaitingOneShot {
    /// Its queue ID, which no stored entry has.
    pub id: QueueEntryId,
    pub repository: RepositoryId,
    /// What it serves, which it ranks with.
    pub serving: Option<Serving>,
    pub work: OneShotWork,
    /// The bytes admission weighs a command or seed build at, none while
    /// its estimate is unknown.
    pub weight: Option<u64>,
    /// All a command or seed build uses once it runs, which a paused
    /// command's `weight` leaves what it holds out of.
    pub footprint: Option<Footprint>,
    /// How long a command or seed build is expected to take, or a paused
    /// one has left of that, none while that is unknown.
    pub runs_for: Option<Duration>,
    pub requested_at: UnixTime,
    pub after_stop: bool,
    /// Whether it is a paused command's resume, which its run's record
    /// keeps rather than a wait's.
    pub resume: bool,
    /// What a command or seed build that has yet to start is expected to
    /// hold in each step from its start, where its key's runs say.
    pub profile: Option<Profile>,
}

/// The work a one-shot run serves, which places it in the queue.
#[derive(Clone)]
pub struct Serving {
    /// The space whose work it serves.
    pub space: SpaceId,
    /// The sequence number of the newest queue entry when it asked, so it
    /// arrives after that entry and before any queued later.
    pub queued_after: i64,
}

/// When a one-shot request arrived, which a command's run after a stop
/// keeps from the request before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    /// The number of the request it arrived as, which orders the requests
    /// that arrived after the same queue entry.
    pub number: u64,
    /// When it asked, which its wait counts from.
    pub requested_at: UnixTime,
}

/// When a one-shot request counts as having asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrivesAs {
    New,
    /// It first asked then, of an earlier daemon or on another machine.
    At(UnixTime),
    /// It runs again as the request that arrived so.
    Again(Arrival),
}

impl ArrivesAs {
    /// The arrival of request `number`, made at `now`. One from a clock
    /// ahead of this one counts from now.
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

/// The queue ID of one-shot request `number`, which no stored entry has.
fn oneshot_id(number: u64) -> QueueEntryId {
    format!("{ONESHOT_PREFIX}{number}").into()
}

const ONESHOT_PREFIX: &str = "oneshot:";

/// The number of the one-shot request whose queue ID is `id`, if it names
/// one.
fn oneshot_number(id: &QueueEntryId) -> Option<u64> {
    id.as_str().strip_prefix(ONESHOT_PREFIX)?.parse().ok()
}

impl AgentQueue {
    /// Keep the blockers of `waits` that `lookups` found cleared, with
    /// those found cleared before that their pooled starts still wait for
    /// or whose claim reads them.
    pub(crate) fn keep_forge_cleared(&self, waits: &PooledWaits, lookups: &Lookups) {
        let mut cleared = self.forge_cleared.lock().unwrap();
        cleared.retain(|blocker| waits.keeps(blocker));
        let found = (waits.offered.iter())
            .filter(|(_, _, target)| matches!(lookups.get(target), Some(Lookup::Cleared(_))));
        cleared.extend(found.cloned());
    }

    /// Whether a forge lookup found `blocker` cleared for its pooled start.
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

    /// The entries with an open hold, or kept for their chat's attach for
    /// less than [`ATTACH_KEEP`].
    pub fn held(&self) -> HashSet<QueueEntryId> {
        let mut held: HashSet<QueueEntryId> = self.holds.lock().unwrap().keys().cloned().collect();
        let mut keeps = self.attach_keeps.lock().unwrap();
        let now = Instant::now();
        keeps.retain(|_, since| now.duration_since(*since) < ATTACH_KEEP);
        held.extend(keeps.keys().cloned());
        held
    }

    /// Keep the entry `id` out of admission until this machine reaches the
    /// hub.
    pub fn await_hub(&self, id: &QueueEntryId) {
        self.hub_waits.lock().unwrap().insert(id.clone());
    }

    /// The entries that wait for the hub, none once this machine `reaches`
    /// it, which ends every wait.
    pub fn hub_waits(&self, reaches: bool) -> HashSet<QueueEntryId> {
        let mut waits = self.hub_waits.lock().unwrap();
        if reaches {
            waits.clear();
        }
        waits.clone()
    }

    /// Keep the daemon from starting the restore `id` until `until`, while
    /// the place its agent ran in may link to carry it out.
    pub fn await_place(&self, id: &QueueEntryId, until: Instant) {
        self.place_waits.lock().unwrap().insert(id.clone(), until);
    }

    /// The restores that still wait for their place.
    pub fn place_waits(&self) -> HashSet<QueueEntryId> {
        let mut waits = self.place_waits.lock().unwrap();
        let now = Instant::now();
        waits.retain(|_, until| now < *until);
        waits.keys().cloned().collect()
    }

    /// Keep the waiting launch `id` out of admission until its chat is
    /// attached to it.
    pub fn keep_for_attach(&self, id: &QueueEntryId) {
        let mut keeps = self.attach_keeps.lock().unwrap();
        keeps.insert(id.clone(), Instant::now());
    }

    /// Let admission take the launch `id` again, its chat attached or not.
    pub fn end_attach_keep(&self, id: &QueueEntryId) {
        self.attach_keeps.lock().unwrap().remove(id);
    }

    /// Record what held back the waiting entries at a pass at `now`, which
    /// `reasons` names, beside the entries it `admitted`.
    pub fn observe_waits(
        &self,
        now: UnixTime,
        reasons: HashMap<QueueEntryId, WaitReason>,
        admitted: &[QueueEntryId],
    ) {
        let mut tallies = self.waits.lock().unwrap();
        *tallies = waits::observed(std::mem::take(&mut tallies), now, reasons, admitted);
    }

    /// How long each reason held back the entry `id` until `now`, as it
    /// leaves the queue for its start. Its tally stays, so an entry that
    /// does not start after all, such as a launch whose space a move takes,
    /// keeps its holds; the next pass that does not see it wait drops it.
    pub fn holds(&self, id: &QueueEntryId, now: UnixTime) -> Vec<Hold> {
        let tally = self.waits.lock().unwrap().get(id).cloned();
        tally.map_or_else(Vec::new, |tally| tally.holds(now))
    }

    /// Hand the idle sweep the idle `agents` an admission pass displaced,
    /// each with the entries whose claims displaced it, and wake it. No
    /// later pass clears them, a held admission's included: work admitted
    /// on an agent's memory claims it no more, so that pass would keep the
    /// agent.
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

    /// Record that admission granted the `admitted` entries, of which those
    /// that displaced an agent live on until the sweep acknowledges it.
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

    /// Whether a pass displaced an agent the idle sweep has yet to
    /// acknowledge.
    pub fn any_displaced(&self) -> bool {
        !self.displaced_agents.lock().unwrap().agents.is_empty()
    }

    /// The displaced agents, for the idle sweep to put to sleep. They stay
    /// until the sweep acknowledges them, so a sweep that fails first
    /// leaves them to the next.
    pub fn displaced_agents(&self) -> Displaced {
        self.displaced_agents.lock().unwrap().clone()
    }

    /// Drop the displacements the idle sweep acted on, as it read them,
    /// `seen`: the passes it read of each agent, which come before any a
    /// later pass added, and the grants that no pass left names.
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

    /// Resolves once a pass displaced an agent.
    pub fn agents_displaced(&self) -> Notified<'_> {
        self.displaced.notified()
    }

    /// Whether the one-shot run `id`, waiting or admitted, still holds its
    /// request.
    pub fn oneshot_lives(&self, id: &QueueEntryId) -> bool {
        let Some(number) = oneshot_number(id) else {
            return false;
        };
        self.oneshots.lock().unwrap().runs.contains_key(&number)
    }

    /// Mark the wrapper of `execution` as waiting over its link to restore its
    /// stopped agent, while the returned link lives. Every process of that
    /// agent has stopped.
    pub fn link_restore(&self, execution: &ExecutionId) -> RestoreLink<'_> {
        self.restore_links
            .lock()
            .unwrap()
            .insert(execution.to_owned(), None);
        // Its restore may be admitted now.
        self.wake();
        RestoreLink {
            queue: self,
            execution: execution.to_owned(),
        }
    }

    /// Mark the place where the agent of `execution` ran, which a terminal
    /// restored, as waiting over its link to carry out the agent's restore,
    /// while the returned link lives.
    pub fn link_place_restore(&self, execution: &ExecutionId) -> RestoreLink<'_> {
        self.place_links
            .lock()
            .unwrap()
            .insert(execution.to_owned());
        self.link_restore(execution)
    }

    /// The executions whose restore a restored place waits to carry out.
    pub fn place_links(&self) -> HashSet<ExecutionId> {
        self.place_links.lock().unwrap().clone()
    }

    /// The executions whose wrapper waits over its link to restore its agent.
    pub fn restore_links(&self) -> HashSet<ExecutionId> {
        self.restore_links.lock().unwrap().keys().cloned().collect()
    }

    /// Record that `grant` admitted the restore of `execution`, if its
    /// wrapper still waits over its link.
    pub fn grant_restore(&self, execution: &ExecutionId, grant: Grant) {
        if let Some(granted) = self.restore_links.lock().unwrap().get_mut(execution) {
            *granted = Some(grant);
        }
    }

    /// Forget what admitted the restore of `execution`, which returns to its
    /// place in the queue.
    pub fn revoke_restore(&self, execution: &ExecutionId) {
        if let Some(granted) = self.restore_links.lock().unwrap().get_mut(execution) {
            *granted = None;
        }
    }

    /// Record that the healthy readings of recovery `epoch` admitted the
    /// restore `id`, which the daemon starts.
    pub fn admit_on_recovery(&self, id: &QueueEntryId, epoch: u64) {
        self.recovery_starts
            .lock()
            .unwrap()
            .insert(id.to_owned(), epoch);
    }

    /// The recovery epoch that admitted the restore `id`, forgotten as its
    /// agent takes it over; none for an entry readings did not admit.
    pub fn take_recovery_start(&self, id: &QueueEntryId) -> Option<u64> {
        self.recovery_starts.lock().unwrap().remove(id)
    }

    /// What admitted the restore of `execution`, if admission did.
    pub fn restore_grant(&self, execution: &ExecutionId) -> Option<Grant> {
        self.restore_links
            .lock()
            .unwrap()
            .get(execution)
            .copied()
            .flatten()
    }

    /// Ask for admission in `repository` for a one-shot run, such as a
    /// review, of the work it is `serving`, which waits in the queue at the
    /// rank of that space; the request and the admission end with the
    /// returned value.
    /// Protection calls `stop` to stop the run; a run it stopped asks again
    /// `after_stop`.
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

    /// Ask for admission in `repository` for a command or seed build,
    /// `measured`, of the work it is `serving`, as [`Self::request_oneshot`]
    /// asks for a review's.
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

    /// Ask for admission in `repository` for the command `measured`, whose
    /// request arrived as `arrival` says: the request waits there, as
    /// [`Self::request_measured`] says.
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
        let number = oneshots.next;
        oneshots.next += 1;
        let arrival = arrives.arrival(number, UnixTime::now());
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

    /// Hold an admission in `repository` until the daemon restarts, for a run a
    /// stopped daemon left whose processes could not be proven stopped.
    pub fn hold_oneshot(&self, repository: &RepositoryId) {
        let review = (None, OneShotWork::Review);
        let admission = self.request(repository, review, (false, ArrivesAs::New), |_| {});
        if let Some(run) = self.oneshots.lock().unwrap().runs.get(&admission.number) {
            run.admitted.send_replace(Some(Instant::now()));
        }
        admission.keep();
    }

    /// The one-shot requests still waiting, in the order they arrived.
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

    /// Stop the admitted reviews `which` picks among those not yet stopped
    /// and not held, returning how many. Commands and seed builds take
    /// their place in the stop order instead.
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

    /// The admitted one-shot runs.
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

    /// The admitted commands and seed builds protection may stop.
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

    /// What the running commands' and seed builds' predicted curves leave
    /// beyond what admission counts them at under `cap`, in each step from
    /// now.
    pub fn relief(&self, cap: MachineCap) -> Profile {
        (self.running_measured().into_iter())
            .filter(|run| run.pause == PauseState::Running)
            .map(|run| run.capped(cap).relief())
            .fold(Profile::default(), |sum, relief| sum.plus(&relief))
    }

    /// Record that the admitted commands and seed builds `passed` passed
    /// the booking of a build ranked above them, as predicted to end first.
    pub fn mark_backfilled(&self, passed: &[QueueEntryId]) {
        let mut oneshots = self.oneshots.lock().unwrap();
        for number in passed.iter().filter_map(oneshot_number) {
            if let Some(run) = oneshots.runs.get_mut(&number) {
                run.backfilled = true;
            }
        }
    }

    /// Let each run of `may_use` use no more than its bytes, which its
    /// record counts as the estimate it was admitted at.
    pub fn limit_to_room(&self, may_use: &[(QueueEntryId, u64)]) {
        let mut oneshots = self.oneshots.lock().unwrap();
        for (id, bytes) in may_use {
            let run = oneshot_number(id).and_then(|number| oneshots.runs.get_mut(&number));
            if let Some(run) = run {
                run.may_use = Some(*bytes);
            }
        }
    }

    /// Keep what admission let each granted CI job of `granted` start with,
    /// for its claim to keep.
    pub fn admit_jobs(&self, granted: impl IntoIterator<Item = (QueueEntryId, AdmittedJob)>) {
        self.job_admissions.lock().unwrap().extend(granted);
    }

    /// What admission let the CI job of `entry` start with, as
    /// [`Self::admit_jobs`] kept it.
    pub fn take_admitted_job(&self, entry: &QueueEntryId) -> Option<AdmittedJob> {
        self.job_admissions.lock().unwrap().remove(entry)
    }

    /// Cancel the waiting command `id` for `reason`, returning whether it
    /// waited.
    /// A paused command is cancelled too, and runs no more.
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

    /// Changes each time a command may start or stop waiting, which
    /// [`Self::waiting_command_spaces`] reads.
    pub fn watch_waiting_commands(&self) -> watch::Receiver<u64> {
        self.commands.subscribe()
    }

    fn commands_changed(&self) {
        self.commands.send_modify(|count| *count += 1);
    }

    /// The spaces where a command waits to run.
    pub fn waiting_command_spaces(&self) -> HashSet<SpaceId> {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.values())
            .filter(|run| matches!(run.work, OneShotWork::Measured(_)) && run.waits())
            .filter_map(|run| Some(run.serving.as_ref()?.space.clone()))
            .collect()
    }

    /// Cancel every command waiting to run in `space` for `reason`,
    /// returning how many waited.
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

    /// End every command that waits to run in a space `ends` takes, for
    /// the stop of those spaces `cause` names, returning their ends.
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

    /// Where the admitted command or seed build `id` runs, once it said.
    pub fn measured_processes(&self, id: &QueueEntryId) -> Option<RunProcesses> {
        let number = oneshot_number(id)?;
        let oneshots = self.oneshots.lock().unwrap();
        oneshots.runs.get(&number)?.processes.clone()
    }

    /// What the admitted command or seed build `id` holds now, if it runs.
    pub fn measured_using(&self, id: &QueueEntryId) -> Option<u64> {
        let number = oneshot_number(id)?;
        let oneshots = self.oneshots.lock().unwrap();
        let run = oneshots.runs.get(&number)?;
        run.admitted.borrow().is_some().then_some(run.using)
    }

    /// What of the admitted command or seed build `id` stays in RAM, which
    /// a pause would push to swap, and whether it can pause now: it runs,
    /// and its wrapper takes pauses.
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

    /// Whether the disk signal stands, which stops every running agent for
    /// the disk stop `protection` without a record.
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

    /// Stop the admitted command or seed build `id` for `cause`, which
    /// `reason` names, returning whether it was there to stop.
    pub fn stop_measured(&self, id: &QueueEntryId, cause: CommandStop, reason: &str) -> bool {
        let Some(number) = oneshot_number(id) else {
            return false;
        };
        let stop = (self.oneshots.lock().unwrap().runs.get_mut(&number))
            .filter(|run| run.admitted.borrow().is_some())
            .and_then(|run| run.take_stop(cause));
        stop.map(|stop| stop(reason)).is_some()
    }

    /// Admit the one-shot request with queue ID `id`, returning whether it
    /// still waited; none when `id` names no one-shot request.
    /// A paused command resumes.
    pub fn admit_oneshot(&self, id: &QueueEntryId) -> Option<bool> {
        self.admit_oneshot_as(id, false)
    }

    /// Admit the one-shot request `id` as [`Self::admit_oneshot`] does,
    /// started by hand whatever the limits: it keeps its memory from
    /// higher-ranked work.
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

    /// Pause the admitted command `id` for higher-ranked work, which
    /// `reason` names, returning whether it was there to pause.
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

    /// The commands whose pause has lasted its limit at `now`, which
    /// [`Self::end_pauses`] stops; this changes nothing.
    pub fn long_pauses(&self, now: Instant) -> LongPauses {
        let oneshots = self.oneshots.lock().unwrap();
        let paused: Vec<(u64, Instant, Duration)> = (oneshots.runs.iter())
            .filter_map(|(number, run)| {
                let limit = run.pause_limit().unwrap_or(Duration::ZERO);
                Some((*number, run.pause_state.since()?, limit))
            })
            .collect();
        LongPauses(expired_pauses(&paused, now))
    }

    /// Stop, for `reason`, the commands of `pauses` still paused, returning
    /// their IDs. A paused command may hold what the work it gave way to
    /// waits for, such as a file lock, which only its stop frees.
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

    /// Whether a command is paused, which the dispatcher's passes end once
    /// its pause lasts too long.
    pub fn any_paused(&self) -> bool {
        (self.oneshots.lock().unwrap().runs.values()).any(|run| run.pause_state.paused())
    }

    /// The swap on disk that paused commands hold, which waits for their
    /// resume rather than counting as memory in use.
    pub fn paused_swap(&self) -> u64 {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.values())
            .filter(|run| run.pause_state.paused())
            .map(|run| run.swapped)
            .fold(0, u64::saturating_add)
    }

    /// Hold back admission while the system shuts down, or admit again,
    /// which wakes the dispatcher. [`Agents::suspend_queue`] calls it under
    /// the queue's gate.
    ///
    /// [`Agents::suspend_queue`]: crate::Agents::suspend_queue
    pub(crate) fn set_suspended(&self, suspended: bool) {
        self.suspended.store(suspended, Ordering::SeqCst);
        if !suspended {
            self.wake();
        }
    }

    pub fn suspended(&self) -> bool {
        self.suspended.load(Ordering::SeqCst)
    }

    /// Hold back admission while the machine sleeps; waking wakes the
    /// dispatcher. Unlike [`Self::suspend`] it never waits for the
    /// admission gate, which a start may hold for longer than the
    /// platform waits for a sleep: an admission pass already past its
    /// check finishes, and the next one admits nothing.
    pub fn sleep(&self, asleep: bool) {
        self.asleep.store(asleep, Ordering::SeqCst);
        if !asleep {
            self.wake();
        }
    }

    /// Hold back admission while the user is away, as [`Self::sleep`]
    /// does while the machine sleeps; their return wakes the dispatcher.
    pub fn away(&self, away: bool) {
        let was = self.away.swap(away, Ordering::SeqCst);
        if was && !away {
            self.wake();
        }
    }

    /// Whether admission waits for the user's return.
    pub fn held_away(&self) -> bool {
        self.away.load(Ordering::SeqCst)
    }

    /// Hold back admission from `since`, while the user paused the
    /// machine, or with none no longer; unpausing wakes the dispatcher.
    pub fn pause(&self, since: Option<UnixTime>) {
        let was = std::mem::replace(&mut *self.paused.lock().unwrap(), since);
        if was.is_some() && since.is_none() {
            self.wake();
        }
    }

    /// Since when admission waits for the user to unpause the machine.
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

    /// Wake the dispatcher, since a slot may have freed or work may fit.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Wake the dispatcher at `at`, when waiting work first runs out of
    /// patience for a warming, rather than when an earlier pass said.
    pub(super) fn wake_at_patience_end(&self, at: Option<UnixTime>) {
        *self.patience_ends.lock().unwrap() = at;
    }

    /// Resolves once something wakes the dispatcher, or waiting work runs out
    /// of patience, which wakes it once.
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

/// A one-shot run's place in the queue, then its admission, while it lives.
pub struct OneShotAdmission<'a> {
    queue: &'a AgentQueue,
    number: u64,
    admitted: watch::Receiver<Option<Instant>>,
}

impl OneShotAdmission<'_> {
    /// Wait until admission lets the run start.
    pub async fn admitted(&mut self) {
        // The sender lives as long as this request.
        let _ = self.admitted.wait_for(Option::is_some).await;
    }

    /// Its queue ID while it waits.
    pub fn id(&self) -> QueueEntryId {
        oneshot_id(self.number)
    }

    /// What admission kept of its run so far: what it counted the run at,
    /// its pauses for higher-ranked work and what Shoal stopped it for.
    pub fn kept(&self) -> Admitted {
        let oneshots = self.queue.oneshots.lock().unwrap();
        (oneshots.runs.get(&self.number)).map_or_else(Admitted::default, OneShot::kept)
    }

    /// Admit it now, whatever the limits, for a run that needs no exclusive
    /// cache.
    #[cfg(test)]
    pub(crate) fn admit_now(&self) {
        self.queue.start_oneshot(&self.id());
    }

    /// Admit it now as the run a wrapper already runs, which an earlier
    /// daemon admitted.
    pub fn admit_running(&self) {
        self.queue.admit_oneshot(&self.id());
    }

    /// Record that the run's processes are `processes`, none while it has
    /// none.
    pub fn runs_as(&self, processes: Option<RunProcesses>) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.processes = processes;
        }
    }

    /// Record that the run holds `memory` bytes now, and `swapped` bytes
    /// of it its reading does not show in RAM.
    pub fn using(&self, memory: u64, swapped: u64) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.using = memory;
            run.swapped = swapped;
        }
    }

    /// Record that `cached` bytes of what the run holds are active page
    /// cache.
    pub fn caching(&self, cached: u64) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.cached = cached;
        }
    }

    /// Record that the paused run's memory went to swap, so its pause
    /// freed what it could, leaving it `memory` bytes in RAM and `swapped`
    /// in swap, which count together with the end of the reclaim.
    pub fn reclaimed(&self, memory: u64, swapped: u64) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        let paused = (oneshots.runs.get_mut(&self.number)).filter(|run| run.pause_state.paused());
        if let Some(run) = paused {
            run.using = memory;
            run.swapped = swapped;
            run.pause_state = run.pause_state.reclaimed();
        }
    }

    /// The bytes in RAM that its stop frees: what it holds beyond its active
    /// page cache, which outlasts it.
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

    /// Let a stop of its space end the run through `end` while it waits.
    pub fn ends_with(&self, end: impl FnOnce(&EndCause) -> Ending + Send + Sync + 'static) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.end = Some(Box::new(end));
        }
    }

    /// Let higher-ranked work pause the run through `pause`.
    pub fn pauses_with(&self, pause: impl Fn(Pausing) + Send + Sync + 'static) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.pause = Some(Box::new(pause));
        }
    }

    /// Keep the admission of a run whose processes may still be running until the
    /// daemon restarts. Protection no longer picks it, as nothing stops it.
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
        // A freed slot may let another entry start.
        self.queue.wake();
    }
}

/// The link of a wrapper that waits to restore its stopped agent, through
/// which admission hands it the restore, while it lives.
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
