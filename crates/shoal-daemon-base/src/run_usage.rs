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

pub const MEDIAN_WINDOW: Duration = Duration::from_secs(7 * 24 * 60 * 60);

const KEPT_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

shoal_store::stored_record! {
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

const BY_REPOSITORY: Index<StoredRuns> = Index {
    name: "by_repository",
    key: |runs| Some(Key::new(runs.repository_id.as_str())),
};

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
    RunKind {
        CiJob => "ci_job",
        Command => "command",
        SeedBuild => "seed_build",
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRuns {
    repository_id: RepositoryId,
    kind: RunKind,
    key: StoredKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    family: Option<Vec<String>>,
    runs: Vec<StoredRun>,
}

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

fn active(seconds: u64, pauses: &[u64]) -> u64 {
    seconds.saturating_sub(pauses.iter().copied().fold(0, u64::saturating_add))
}

impl StoredRun {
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

    fn timed(&self) -> Option<u64> {
        (self.whole && !self.oom_killed).then_some(self.duration)?
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunKey {
    CiJob {
        workflow: String,
        name: String,
        labels: JobLabels,
    },
    Command(CommandKey),
    SeedBuild {
        cache: String,
    },
}

impl RunKey {
    pub fn ci_job(job: &QueuedJob) -> Self {
        Self::CiJob {
            workflow: job.run.workflow.clone().unwrap_or_default(),
            name: job.job.name.clone(),
            labels: job.job.labels.clone(),
        }
    }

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

    /// One job may do other work on other runners, so its runs under other
    /// labels say nothing.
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

    fn family(&self) -> Option<Vec<String>> {
        let Self::Command(key) = self else {
            return None;
        };
        Some(key.family()?.to_vec())
    }

    fn runs<'s>(&self, state: &'s State, repository: &RepositoryId) -> Option<&'s StoredRuns> {
        state.get::<RunsKind>(&runs_key(repository, self.kind(), &self.stored()))
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum StoredKey {
    CiJob(String, String, JobLabels),
    Command(CommandKey),
    SeedBuild(Seed),
}

impl StoredKey {
    fn text(&self) -> String {
        serde_json::to_string(self).expect("a run key serializes")
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Seed {
    cache: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunUsage {
    pub ended_at: UnixTime,
    pub peak_memory: u64,
    pub duration: Duration,
    pub whole: bool,
    pub oom_killed: bool,
    pub estimate: Option<u64>,
    pub pauses: Vec<Duration>,
    pub stop: Option<RunStop>,
    pub curve: Curve,
    pub after_stop: bool,
    pub failed: bool,
    pub shortfall: Option<u64>,
    /// The execution of the request's first run, which the runs its wrapper
    /// reran after a stop share.
    pub request: Option<ExecutionId>,
    pub lesson: Option<Lesson>,
    pub arguments: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunStop {
    Protection,
    Displaced,
    LongPause,
    Other,
}

impl RunStop {
    pub fn of_command(stop: &CommandStop) -> Self {
        match stop {
            CommandStop::Protection { .. } => Self::Protection,
            CommandStop::Displaced { .. } => Self::Displaced,
            CommandStop::LongPause => Self::LongPause,
        }
    }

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

#[derive(Debug, Clone, PartialEq)]
pub struct RecordedRun {
    pub repository: RepositoryId,
    pub key: RunKey,
    pub usage: RunUsage,
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MedianDuration {
    pub repository: RepositoryId,
    pub run: String,
    pub seconds: u64,
}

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

pub fn median_duration(
    state: &State,
    (repository, key): (&RepositoryId, &RunKey),
    now: UnixTime,
) -> Option<Duration> {
    let runs = key.runs(state, repository)?;
    median_since(runs, now - MEDIAN_WINDOW).map(Duration::from_secs)
}

fn median_since(runs: &StoredRuns, since: UnixTime) -> Option<u64> {
    let in_window = (runs.runs.iter()).filter(|run| run.ended_at >= since);
    let mut durations: Vec<u64> = in_window.filter_map(StoredRun::timed).collect();
    if durations.is_empty() {
        return None;
    }
    durations.sort_unstable();
    Some(median(&durations))
}

pub fn median(sorted: &[u64]) -> u64 {
    let middle = sorted.len() / 2;
    match sorted.len() % 2 {
        1 => sorted[middle],
        _ => (sorted[middle - 1] + sorted[middle]) / 2,
    }
}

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

#[cfg(any(test, feature = "test-support"))]
pub fn kept_runs(state: &State) -> usize {
    (state.all::<RunsKind>()).map(|runs| runs.runs.len()).sum()
}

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
