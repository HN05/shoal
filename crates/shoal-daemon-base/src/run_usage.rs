//! What the runs Shoal measures used, kept by repository, kind and key, and
//! what a run of a key is expected to use and how long it is expected to
//! take, which admission plans it by: each a central prediction and a margin
//! its prediction errors set.
//! docs/design/queue.md says why the estimate reads what it does.
use shoal_store::Write;
use std::{collections::HashMap, time::Duration};

use crate::jobs::JobStop;
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_curves::{Curve, Lesson};
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId};
use shoal_protocol::forge::ci::runner::JobLabels;
use shoal_protocol::model::QueuedJob;
use shoal_protocol::placement::snapshot::DEMAND_WINDOW;
use shoal_protocol::runs::{CommandKey, CommandStop};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State};

use crate::time::UnixTime;

mod calibration;
mod commands;
mod curves;
mod estimates;
mod history;
mod interruptions;
mod job_model;
use job_model::uncleared_stops;
mod jobs;
mod lower_bounds;
mod outlooks;
#[cfg(any(test, feature = "test-support"))]
pub mod recorded;
pub use calibration::{COVERED, overrun_bound};
use calibration::{Measure, OBSERVED_RUNS, Observation, Ran};
pub use curves::{Predicted, earlier_curves, predicted, predictions_miss_by};
pub use estimates::{expected_command_memory, expected_memory};
pub use history::RunHistory;
pub use interruptions::{Interruptions, interruptions};
pub use job_model::{COVERED_PER_JOB, Floors, JobFloor, JobModel};
pub use jobs::{Jobs, RecordedJobCost, expected_jobs};
pub use lower_bounds::{
    expected_job_jobs, expected_job_memory, job_admitted_at, lower_bound_after_stop,
};
pub use outlooks::{Asked, forecast, with_lesson};

/// How far back the runs a key's median duration reads ended, which the
/// hub compares machines' speeds by.
pub const MEDIAN_WINDOW: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How long a key's runs are kept after its latest one ended.
const KEPT_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

shoal_store::stored_record! {
    /// The kept runs of one key of a repository, which go with the
    /// repository.
    pub(crate) RunsKind(StoredRuns) kind run_usage {
        const REFERENCES: &'static [Reference<StoredRuns>] = &[Reference::kind::<RepositoryKind>(
            "repository",
            |runs| Some(Key::new(runs.repository_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredRuns>] = &[BY_REPOSITORY, BY_FAMILY];

        fn key(runs: &StoredRuns) -> Key {
            runs_key(&runs.repository_id, runs.kind, &runs.key)
        }
    }
    schema = crate::SCHEMA;
    writer = RunsWriter;
    samples = tests::runs();
}

/// The keys of each repository.
const BY_REPOSITORY: Index<StoredRuns> = Index {
    name: "by_repository",
    key: |runs| Some(Key::new(runs.repository_id.as_str())),
};

/// The command keys of each family of a repository.
const BY_FAMILY: Index<StoredRuns> = Index {
    name: "by_family",
    key: |runs| Some(family_key(&runs.repository_id, runs.family.as_ref()?)),
};

fn runs_key(repository: &RepositoryId, kind: RunKind, key: &StoredKey) -> Key {
    Key::of(&[repository.as_str(), kind.as_str(), &key.text()])
}

fn family_key(repository: &RepositoryId, family: &[String]) -> Key {
    let family = serde_json::to_string(family).expect("strings serialize");
    Key::of(&[repository.as_str(), &family])
}

shoal_states::states! {
    /// What kind of run a key names.
    RunKind {
        CiJob => "ci_job",
        Command => "command",
        SeedBuild => "seed_build",
    }
}

/// The runs of one key of a repository, the latest first, and the family
/// of a `shoal run` command's key, the words its runs share.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRuns {
    repository_id: RepositoryId,
    kind: RunKind,
    key: StoredKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    family: Option<Vec<String>>,
    runs: Vec<StoredRun>,
}

/// What a run used and how it ended: the most memory it held, and how long
/// it ran, which a run recorded before Shoal measured that lacks; with what
/// admission counted it at, the seconds of each of its pauses and what
/// Shoal stopped it for, which a run recorded before Shoal kept them lacks;
/// its memory and CPU over time, empty for a run recorded before Shoal kept
/// that; whether it ran again after a stop and whether it failed, false
/// for a run recorded before Shoal kept them; and how far it used more
/// than its prediction said, none for a run nothing predicted or recorded
/// before Shoal kept that; what it taught of forecasts, none where it told
/// too little; and whether arguments followed its configured command, none
/// for other runs and where nothing said.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct StoredRun {
    ended_at: UnixTime,
    peak_memory: u64,
    duration: Option<u64>,
    whole: bool,
    oom_killed: bool,
    estimate: Option<u64>,
    pauses: Vec<u64>,
    stop: Option<RunStop>,
    curve: Curve,
    after_stop: bool,
    failed: bool,
    shortfall: Option<u64>,
    request: Option<ExecutionId>,
    lesson: Option<Lesson>,
    arguments: Option<bool>,
}

/// The seconds of a run that took `seconds` with `pauses`, its pauses left
/// out.
fn active(seconds: u64, pauses: &[u64]) -> u64 {
    seconds.saturating_sub(pauses.iter().copied().fold(0, u64::saturating_add))
}

impl StoredRun {
    /// What it tells its key's estimate of `measure`, none where that
    /// estimate reads it not.
    fn observation(&self, measure: Measure) -> Option<Observation> {
        measure.observe(Ran {
            peak: self.peak_memory,
            estimate: self.estimate,
            active: (self.duration).map(|duration| active(duration, &self.pauses)),
            whole: self.whole,
            oom_killed: self.oom_killed,
            jobs: self.curve.most_jobs(),
        })
    }

    /// The duration a median reads of it, of those in its window: none
    /// where it ran short of whole, the OOM killer hit it or it recorded
    /// none.
    fn timed(&self) -> Option<u64> {
        (self.whole && !self.oom_killed).then_some(self.duration)?
    }
}

/// What tells runs apart whose peaks one estimate reads.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunKey {
    /// A CI job, by its workflow, its job name and the labels it asked its
    /// runner for: one job may do other work on other runners.
    CiJob {
        workflow: String,
        name: String,
        labels: JobLabels,
    },
    /// A `shoal run` command.
    Command(CommandKey),
    /// The warming of one of the repository's caches.
    SeedBuild { cache: String },
}

impl RunKey {
    /// The key of the runs of `job`.
    pub fn ci_job(job: &QueuedJob) -> Self {
        Self::CiJob {
            workflow: job.run.workflow.clone().unwrap_or_default(),
            name: job.job.name.clone(),
            labels: job.job.labels.clone(),
        }
    }

    /// The key a record of `kind` keeps as `stored`.
    fn of(kind: RunKind, stored: &StoredKey) -> Result<Self> {
        Ok(match (kind, stored) {
            (RunKind::CiJob, StoredKey::CiJob(workflow, name, labels)) => Self::CiJob {
                workflow: workflow.clone(),
                name: name.clone(),
                labels: labels.clone(),
            },
            (RunKind::Command, StoredKey::Command(key)) => Self::Command(key.clone()),
            (RunKind::SeedBuild, StoredKey::SeedBuild(seed)) => Self::SeedBuild {
                cache: seed.cache.clone(),
            },
            (kind, _) => anyhow::bail!("a run of kind {kind} keeps a key of another kind"),
        })
    }

    fn kind(&self) -> RunKind {
        match self {
            Self::CiJob { .. } => RunKind::CiJob,
            Self::Command(_) => RunKind::Command,
            Self::SeedBuild { .. } => RunKind::SeedBuild,
        }
    }

    /// The key as its record keeps it, within its kind.
    fn stored(&self) -> StoredKey {
        match self {
            Self::CiJob {
                workflow,
                name,
                labels,
            } => StoredKey::CiJob(workflow.clone(), name.clone(), labels.clone()),
            Self::Command(key) => StoredKey::Command(key.clone()),
            Self::SeedBuild { cache } => StoredKey::SeedBuild(Seed {
                cache: cache.clone(),
            }),
        }
    }

    /// Whether a margin, job cost or forecast of this key may read the runs
    /// `kept` keeps where its own say too little: those of any key but this CI
    /// job's under other labels, whose work may differ far from its own.
    fn borrows_from(&self, kept: &StoredKey) -> bool {
        match (self, kept) {
            (
                Self::CiJob {
                    workflow,
                    name,
                    labels,
                },
                StoredKey::CiJob(kept_workflow, kept_name, kept_labels),
            ) => (workflow, name) != (kept_workflow, kept_name) || labels == kept_labels,
            _ => true,
        }
    }

    /// The family of a command, none for other keys and configured
    /// commands.
    fn family(&self) -> Option<Vec<String>> {
        let Self::Command(key) = self else {
            return None;
        };
        Some(key.family()?.to_vec())
    }

    /// The record of this key's runs in `repository`.
    fn runs<'s>(&self, state: &'s State, repository: &RepositoryId) -> Option<&'s StoredRuns> {
        state.get::<RunsKind>(&runs_key(repository, self.kind(), &self.stored()))
    }
}

/// A [`RunKey`] as its record keeps it, without its kind.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum StoredKey {
    /// A CI job's workflow, name and labels.
    CiJob(String, String, JobLabels),
    Command(CommandKey),
    SeedBuild(Seed),
}

impl StoredKey {
    /// The key as JSON, which tells it from other keys on every machine.
    fn text(&self) -> String {
        serde_json::to_string(self).expect("a run key serializes")
    }
}

/// The key of a seed build: the cache it warms.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Seed {
    cache: String,
}

/// What a run used.
#[derive(Debug, Clone, PartialEq)]
pub struct RunUsage {
    pub ended_at: UnixTime,
    /// The most memory it held, what it had swapped out included.
    pub peak_memory: u64,
    pub duration: Duration,
    /// Whether it ran to its end, rather than being cut short, as when load
    /// protection or the user stopped it.
    pub whole: bool,
    /// Whether the kernel's OOM killer killed a process of it.
    pub oom_killed: bool,
    /// The bytes admission counted it at as it started, none where it
    /// counted none.
    pub estimate: Option<u64>,
    /// How long each pause higher-ranked work made it take lasted.
    pub pauses: Vec<Duration>,
    /// What Shoal stopped it for, where Shoal cut it short.
    pub stop: Option<RunStop>,
    /// Its memory and CPU over time.
    pub curve: Curve,
    /// Whether it ran again after Shoal stopped the run before it.
    pub after_stop: bool,
    /// Whether it ended in a failure of its own.
    pub failed: bool,
    /// The most bytes it used beyond what its prediction said it needed,
    /// none where nothing predicted it.
    pub shortfall: Option<u64>,
    /// The request it ran for, by the execution of the request's first run,
    /// which the runs its wrapper reran after a stop share; none where
    /// nothing said, as for a run kept before Shoal kept that.
    pub request: Option<ExecutionId>,
    /// What it taught of forecasts, as [`with_lesson`] reads it.
    pub lesson: Option<Lesson>,
    /// Whether arguments followed the configured command it ran, never
    /// which; none for other runs and where nothing said, as for a run
    /// kept before Shoal kept that.
    pub arguments: Option<bool>,
}

/// What Shoal stopped a run for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunStop {
    /// Load or disk protection.
    Protection,
    /// Higher-ranked work took its memory where a pause could not free it.
    Displaced,
    /// A pause for higher-ranked work outlasted its limit.
    LongPause,
    /// Anything else, such as `shoal stop` or the machine's sleep.
    Other,
}

impl RunStop {
    /// What Shoal stopped a command's or seed build's run for, as `stop`
    /// names it.
    pub fn of_command(stop: &CommandStop) -> Self {
        match stop {
            CommandStop::Protection { .. } => Self::Protection,
            CommandStop::Displaced { .. } => Self::Displaced,
            CommandStop::LongPause => Self::LongPause,
        }
    }

    /// What Shoal stopped a CI job's run for, as `stop` names it.
    pub fn of_job(stop: JobStop) -> Self {
        match stop {
            JobStop::Overload(_) => Self::Protection,
            JobStop::DiskSpace { .. }
            | JobStop::Stop
            | JobStop::DaemonStop
            | JobStop::SystemShutdown
            | JobStop::Sleep
            | JobStop::Pause
            | JobStop::Removal
            | JobStop::Overrun
            | JobStop::Untaken
            | JobStop::Signal(_) => Self::Other,
        }
    }
}

impl RunUsage {
    /// The record its key's record keeps of it.
    fn stored(&self) -> StoredRun {
        StoredRun {
            ended_at: self.ended_at,
            peak_memory: self.peak_memory,
            duration: Some(self.duration.as_secs()),
            whole: self.whole,
            oom_killed: self.oom_killed,
            estimate: self.estimate,
            pauses: self.pauses.iter().map(Duration::as_secs).collect(),
            stop: self.stop,
            curve: self.curve.clone(),
            after_stop: self.after_stop,
            failed: self.failed,
            shortfall: self.shortfall,
            request: self.request.clone(),
            lesson: self.lesson,
            arguments: self.arguments,
        }
    }

    /// The run `stored` keeps, which counts a duration it did not record as
    /// none.
    fn of(stored: &StoredRun) -> Self {
        Self {
            ended_at: stored.ended_at,
            peak_memory: stored.peak_memory,
            duration: Duration::from_secs(stored.duration.unwrap_or(0)),
            whole: stored.whole,
            oom_killed: stored.oom_killed,
            estimate: stored.estimate,
            pauses: stored
                .pauses
                .iter()
                .copied()
                .map(Duration::from_secs)
                .collect(),
            stop: stored.stop,
            curve: stored.curve.clone(),
            after_stop: stored.after_stop,
            failed: stored.failed,
            shortfall: stored.shortfall,
            request: stored.request.clone(),
            lesson: stored.lesson,
            arguments: stored.arguments,
        }
    }
}

/// A run a key's record keeps, with its repository and key.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedRun {
    pub repository: RepositoryId,
    pub key: RunKey,
    pub usage: RunUsage,
}

/// Keep `run` as the latest run of `key` in `repository`, forgetting the
/// runs no estimate reads any more.
pub fn record_run(db: &Write<'_>, repository: &RepositoryId, key: &RunKey, run: &RunUsage) {
    let state = db.state();
    let mut runs = key
        .runs(&state, repository)
        .cloned()
        .unwrap_or_else(|| StoredRuns {
            repository_id: repository.clone(),
            kind: key.kind(),
            key: key.stored(),
            family: key.family(),
            runs: Vec::new(),
        });
    let stored = run.stored();
    // A run ending with an earlier one counts as the later.
    let at = (runs.runs.iter()).position(|kept| kept.ended_at <= run.ended_at);
    runs.runs.insert(at.unwrap_or(runs.runs.len()), stored);
    let ended = run.ended_at;
    let gone = unread(&runs.runs, ended - MEDIAN_WINDOW, ended - DEMAND_WINDOW);
    runs.runs = (runs.runs.into_iter().enumerate())
        .filter(|(at, _)| !gone.contains(at))
        .map(|(_, run)| run)
        .collect();
    db.put(&RunsWriter::new(), runs);
    forget_idle_keys(db, ended - KEPT_FOR);
}

/// The runs of every key that ended since `since`, the earliest first.
pub fn runs_since(state: &State, since: UnixTime) -> Result<Vec<RecordedRun>> {
    let mut recorded = Vec::new();
    for runs in state.all::<RunsKind>() {
        let key = RunKey::of(runs.kind, &runs.key)?;
        let ended = (runs.runs.iter().rev()).filter(|run| run.ended_at >= since);
        recorded.extend(ended.map(|run| RecordedRun {
            repository: runs.repository_id.clone(),
            key: key.clone(),
            usage: RunUsage::of(run),
        }));
    }
    recorded.sort_by_key(|run| run.usage.ended_at);
    Ok(recorded)
}

/// How long the CI jobs and commands of each repository ran, of those that
/// ended since `since`, which placement reads as the repository's demand.
pub fn busy_since(state: &State, since: UnixTime) -> HashMap<RepositoryId, Duration> {
    let mut busy: HashMap<RepositoryId, Duration> = HashMap::new();
    let demanding = (state.all::<RunsKind>())
        .filter(|runs| matches!(runs.kind, RunKind::CiJob | RunKind::Command));
    for runs in demanding {
        let ended = (runs.runs.iter()).filter(|run| run.ended_at >= since);
        for seconds in ended.filter_map(|run| run.duration) {
            *busy.entry(runs.repository_id.clone()).or_default() += Duration::from_secs(seconds);
        }
    }
    busy
}

/// The median duration of a key's runs, which the hub compares machines'
/// speeds by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MedianDuration {
    pub repository: RepositoryId,
    /// The key's kind and text as its record keeps them, which tell it from
    /// other keys on every machine.
    pub run: String,
    pub seconds: u64,
}

/// The median duration of each key's whole runs that ended in the
/// [`MEDIAN_WINDOW`] before `now`, leaving out those the OOM killer hit,
/// which ran short of memory rather than at the machine's speed, by
/// repository and key.
pub fn median_durations(state: &State, now: UnixTime) -> Vec<MedianDuration> {
    let since = now - MEDIAN_WINDOW;
    let mut medians: Vec<MedianDuration> = (state.all::<RunsKind>())
        .filter_map(|runs| {
            Some(MedianDuration {
                repository: runs.repository_id.clone(),
                run: format!("{} {}", runs.kind, runs.key.text()),
                seconds: median_since(runs, since)?,
            })
        })
        .collect();
    medians.sort_by(|a, b| (&a.repository, &a.run).cmp(&(&b.repository, &b.run)));
    medians
}

/// The median duration of the runs of `key` in `repository`, as
/// [`median_durations`] reads them; none without such a run.
pub fn median_duration(
    state: &State,
    (repository, key): (&RepositoryId, &RunKey),
    now: UnixTime,
) -> Option<Duration> {
    let runs = key.runs(state, repository)?;
    median_since(runs, now - MEDIAN_WINDOW).map(Duration::from_secs)
}

/// The median duration in seconds of the whole runs of `runs` that ended
/// since `since`, leaving out those the OOM killer hit; none without one.
fn median_since(runs: &StoredRuns, since: UnixTime) -> Option<u64> {
    let in_window = (runs.runs.iter()).filter(|run| run.ended_at >= since);
    let mut durations: Vec<u64> = in_window.filter_map(StoredRun::timed).collect();
    if durations.is_empty() {
        return None;
    }
    durations.sort_unstable();
    Some(median(&durations))
}

/// The median of `sorted`, which holds at least one duration.
pub fn median(sorted: &[u64]) -> u64 {
    let middle = sorted.len() / 2;
    match sorted.len() % 2 {
        1 => sorted[middle],
        _ => (sorted[middle - 1] + sorted[middle]) / 2,
    }
}

/// The places in `runs`, one key's latest first, of the runs that neither
/// an estimate, nor an outlook, nor a median from `median_since`, nor
/// placement's demand from `demand_since` reads: runs an estimate reads
/// before the latest [`OBSERVED_RUNS`], and the others once the key has one
/// it reads.
fn unread(runs: &[StoredRun], median_since: UnixTime, demand_since: UnixTime) -> Vec<usize> {
    let floors = holding_floors(runs);
    let own = outlooks::read_as_own(runs);
    let estimated: Vec<usize> = (runs.iter().enumerate())
        .filter(|(_, run)| run.observation(Measure::Memory).is_some())
        .take(OBSERVED_RUNS)
        .map(|(at, _)| at)
        .collect();
    let has_observed = !estimated.is_empty();
    let read_by_median = |run: &StoredRun| run.timed().is_some() && run.ended_at >= median_since;
    (runs.iter().enumerate())
        .filter(|(_, run)| run.ended_at < demand_since)
        .filter(|(at, _)| !estimated.contains(at) && !floors.contains(at) && !own.contains(at))
        .filter(|(_, run)| !read_by_median(run))
        .filter(|(_, run)| run.observation(Measure::Memory).is_some() || has_observed)
        .map(|(at, _)| at)
        .collect()
}

/// The places in `runs`, one key's latest first, of the stops whose floors
/// no later whole run cleared, which a model reads however old.
fn holding_floors(runs: &[StoredRun]) -> Vec<usize> {
    let earliest_first: Vec<(Option<u32>, Observation)> = (runs.iter().rev())
        .map(|run| (run.curve.most_jobs(), run.observation(Measure::Memory)))
        .filter_map(|(jobs, observation)| Some((jobs, observation?)))
        .collect();
    let observed: Vec<usize> = (runs.iter().enumerate().rev())
        .filter(|(_, run)| run.observation(Measure::Memory).is_some())
        .map(|(at, _)| at)
        .collect();
    (uncleared_stops(&earliest_first).into_iter())
        .map(|at| observed[at])
        .collect()
}

/// How many runs every key keeps, which tests of the subsystems that
/// record them read.
#[cfg(any(test, feature = "test-support"))]
pub fn kept_runs(state: &State) -> usize {
    (state.all::<RunsKind>()).map(|runs| runs.runs.len()).sum()
}

/// Forget every key whose latest run ended before `before`.
fn forget_idle_keys(db: &Write<'_>, before: UnixTime) {
    let state = db.state();
    for runs in state.all::<RunsKind>() {
        let latest = runs.runs.iter().map(|run| run.ended_at).max();
        if latest.is_none_or(|latest| latest < before) {
            let key = runs_key(&runs.repository_id, runs.kind, &runs.key);
            db.remove(&RunsWriter::new(), &key);
        }
    }
}

#[cfg(test)]
mod tests;
