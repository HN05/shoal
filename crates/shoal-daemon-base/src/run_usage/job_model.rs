//! What a build under a jobserver is expected to hold at each number of
//! jobs: a fixed overhead and a cost per job, fitted to its key's runs at
//! the jobs each ran. `docs/design/queue.md` gives the rule under Expected
//! memory by jobs.
use std::collections::BTreeMap;

use shoal_protocol::runs::EstimateSource;

use super::{
    RunKey,
    calibration::{CENTRAL_RUNS, ENOUGH_ERRORS, Measure, OBSERVED_RUNS, Observation, quantile},
    estimates::{Observed, Runs, Scope},
};

/// The fewest whole runs at one number of jobs a fit reads at it.
const FITTED_RUNS: usize = 3;

/// The share of the errors per job a margin covers.
pub const COVERED_PER_JOB: f64 = 0.95;

/// What a run of a key is expected to hold at each number of jobs, up to
/// the most jobs a whole run it read ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobModel {
    /// The bytes a run holds whatever its jobs.
    pub base: u64,
    /// The bytes each job adds, up to `fitted_jobs`.
    pub per_job: u64,
    pub fitted_jobs: u32,
    /// The bytes each job adds for how far the fit misses.
    pub margin_per_job: u64,
    /// Whose errors set `margin_per_job`.
    pub errors: EstimateSource,
    pub floor: Option<JobFloor>,
}

/// What the runs at known jobs since the latest whole one needed at
/// least: the highest peak any reached, from the fewest jobs any ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobFloor {
    pub jobs: u32,
    pub bytes: u64,
}

impl JobModel {
    /// The bytes a run is predicted to hold at `jobs`, no more than
    /// `fitted_jobs`, before its margin.
    pub fn fitted(&self, jobs: u32) -> u64 {
        let jobs = u64::from(jobs.min(self.fitted_jobs));
        (self.base).saturating_add(self.per_job.saturating_mul(jobs))
    }

    pub fn margin(&self, jobs: u32) -> u64 {
        self.margin_per_job.saturating_mul(u64::from(jobs.max(1)))
    }

    /// The bytes a run at `jobs` needs at least, as runs stopped at as
    /// many jobs or fewer say.
    pub fn floor(&self, jobs: u32) -> u64 {
        (self.floor)
            .filter(|floor| jobs >= floor.jobs)
            .map_or(0, |floor| floor.bytes)
    }
}

/// What the runs of `key` in `runs` say it holds at each number of jobs,
/// none while no number of jobs has [`FITTED_RUNS`] whole runs or no run
/// of its repository says how far a fit misses.
pub(super) fn job_model<R: Runs + ?Sized>(runs: &R, key: &RunKey) -> Option<JobModel> {
    let own = at_jobs(runs.observed(Scope::Key(key), Measure::Memory));
    let fit = Fit::of(&own)?;
    let (errors, source) = match errors(&own) {
        own if own.len() >= ENOUGH_ERRORS => (own, EstimateSource::Own),
        _ => (repository_errors(runs), EstimateSource::Repository),
    };
    let margin = (!errors.is_empty()).then(|| quantile(errors, COVERED_PER_JOB).max(0.0))?;
    Some(JobModel {
        base: fit.base as u64,
        per_job: fit.per_job as u64,
        fitted_jobs: fit.jobs,
        margin_per_job: margin as u64,
        errors: source,
        floor: floor(&own),
    })
}

/// A run that recorded the jobs it ran, and what it tells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct AtJobs {
    pub(super) jobs: u32,
    pub(super) observation: Observation,
}

/// The latest [`OBSERVED_RUNS`] of `observed` that recorded their jobs,
/// the earliest first.
fn at_jobs(observed: Vec<Observed>) -> Vec<AtJobs> {
    let mut runs: Vec<AtJobs> = (observed.into_iter())
        .filter_map(|run| {
            Some(AtJobs {
                jobs: run.jobs?.max(1),
                observation: run.observation,
            })
        })
        .collect();
    runs.drain(..runs.len().saturating_sub(OBSERVED_RUNS));
    runs
}

/// A fixed overhead and a cost per job, fitted to the latest
/// [`CENTRAL_RUNS`] whole runs at each number of jobs that has
/// [`FITTED_RUNS`] of them, by the median of the slopes between each two
/// at different jobs. One run far from the rest moves it little, and a
/// number of jobs few runs ran sets nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fit {
    pub(super) base: f64,
    pub(super) per_job: f64,
    /// The most jobs a run it read ran.
    pub(super) jobs: u32,
}

impl Fit {
    /// None while no number of jobs has [`FITTED_RUNS`] whole runs. Runs
    /// at one number of jobs alone cost no more per job up to it.
    pub(super) fn of(runs: &[AtJobs]) -> Option<Self> {
        let whole = well_run(latest_whole(runs));
        let jobs = whole.iter().map(|(jobs, _)| *jobs).max()?;
        let per_job = median_slope(&whole);
        let overheads = (whole.iter()).map(|(jobs, peak)| peak - per_job * f64::from(*jobs));
        Some(Self {
            base: quantile(overheads.collect(), 0.5).max(0.0),
            per_job,
            jobs,
        })
    }

    fn at(&self, jobs: u32) -> f64 {
        self.base + self.per_job * f64::from(jobs.min(self.jobs))
    }
}

/// The jobs and peak of the latest [`CENTRAL_RUNS`] whole runs of `runs`.
fn latest_whole(runs: &[AtJobs]) -> Vec<(u32, f64)> {
    (runs.iter().rev())
        .filter_map(|run| Some((run.jobs, run.observation.exact()?)))
        .take(CENTRAL_RUNS)
        .collect()
}

/// The runs of `whole` at the numbers of jobs at least [`FITTED_RUNS`] of
/// them ran.
fn well_run(whole: Vec<(u32, f64)>) -> Vec<(u32, f64)> {
    let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
    for (jobs, _) in &whole {
        *counts.entry(*jobs).or_default() += 1;
    }
    (whole.into_iter())
        .filter(|(jobs, _)| counts[jobs] >= FITTED_RUNS)
        .collect()
}

/// The median of the slopes between each two of `whole` at different jobs,
/// never below nothing; nothing where all ran the same jobs.
fn median_slope(whole: &[(u32, f64)]) -> f64 {
    let slopes: Vec<f64> = (whole.iter().enumerate())
        .flat_map(|(at, one)| whole[at + 1..].iter().map(move |other| (one, other)))
        .filter(|((one, _), (other, _))| one != other)
        .map(|((one, at_one), (other, at_other))| {
            (at_other - at_one) / (f64::from(*other) - f64::from(*one))
        })
        .collect();
    match slopes.is_empty() {
        true => 0.0,
        false => quantile(slopes, 0.5).max(0.0),
    }
}

/// How far each run missed, per job, the fit of the runs before it. A run
/// past the most jobs that fit read is priced at its key's job cost
/// instead, and tells the fit nothing. A run that needed more than it
/// reached counts only where it reached past the fit.
pub(super) fn errors(runs: &[AtJobs]) -> Vec<f64> {
    (runs.iter().enumerate())
        .filter_map(|(at, run)| {
            let fit = Fit::of(&runs[..at]).filter(|fit| run.jobs <= fit.jobs)?;
            let predicted = fit.at(run.jobs);
            let reached = match run.observation {
                Observation::Exact(reached) => reached as f64,
                Observation::AtLeast(reached) if reached as f64 > predicted => reached as f64,
                Observation::AtLeast(_) => return None,
            };
            Some((reached - predicted) / f64::from(run.jobs))
        })
        .collect()
}

/// The errors of every key of the repository, each against its own runs.
fn repository_errors<R: Runs + ?Sized>(runs: &R) -> Vec<f64> {
    let mut keys: BTreeMap<(String, String), Vec<Observed>> = BTreeMap::new();
    for run in runs.observed(Scope::Repository, Measure::Memory) {
        keys.entry(run.key.clone()).or_default().push(run);
    }
    (keys.into_values())
        .flat_map(|key| errors(&at_jobs(key)))
        .collect()
}

/// The highest peak of the runs since the latest whole one that needed
/// more than they reached, from the fewest jobs any of them ran.
fn floor(runs: &[AtJobs]) -> Option<JobFloor> {
    (runs.iter().rev())
        .map_while(|run| match run.observation {
            Observation::AtLeast(bytes) => Some(JobFloor {
                jobs: run.jobs,
                bytes,
            }),
            Observation::Exact(_) => None,
        })
        .reduce(|one, other| JobFloor {
            jobs: one.jobs.min(other.jobs),
            bytes: one.bytes.max(other.bytes),
        })
}

#[cfg(test)]
mod tests;
