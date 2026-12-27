//! What a build under a jobserver is expected to hold at each number of
//! jobs: a fixed overhead and a cost per job, fitted to its key's runs at
//! the jobs each ran. `docs/design/queue.md` gives the rule under Expected
//! memory by jobs.
use std::collections::BTreeMap;

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::runs::EstimateSource;

mod floors;
pub use floors::Floors;
pub(super) use floors::uncleared_stops;

use super::{
    RunKey,
    calibration::{
        CENTRAL_RUNS, Measure, OBSERVED_RUNS, Observation, enough_errors, once_per_request,
        quantile, raises,
    },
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
    pub floors: Floors,
}

/// What a run stopped at `jobs` needed at least: the bytes it reached.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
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

    /// The bytes a run is predicted to hold at `jobs` before its margin,
    /// each job past `fitted_jobs` at `job_cost`.
    pub fn central(&self, jobs: u32, job_cost: u64) -> u64 {
        let past = u64::from(jobs.saturating_sub(self.fitted_jobs));
        (self.fitted(jobs)).saturating_add(job_cost.saturating_mul(past))
    }

    pub fn margin(&self, jobs: u32) -> u64 {
        self.margin_per_job.saturating_mul(u64::from(jobs.max(1)))
    }

    /// What admission counts a run at `jobs` at, each job past
    /// `fitted_jobs` at `job_cost`: its prediction with its margin, and no
    /// less than its floors.
    pub fn counted(&self, jobs: u32, job_cost: u64) -> u64 {
        let predicted = self
            .central(jobs, job_cost)
            .saturating_add(self.margin(jobs));
        predicted.max(self.floors.at(jobs))
    }
}

/// What the runs of `key` in `runs` say a run holds at each number of
/// jobs, where it reruns the request whose first run was `rerun_of`, if any; none while no number of jobs has [`FITTED_RUNS`] whole runs or no
/// run of its repository says how far a fit misses. Its margin reads its
/// key's errors once they are [enough](enough_errors) for its quantile,
/// else its repository's.
pub(super) fn job_model<R: Runs + ?Sized>(
    runs: &R,
    key: &RunKey,
    rerun_of: Option<&ExecutionId>,
) -> Option<JobModel> {
    let observed = runs.observed(Scope::Key(key), Measure::Memory);
    let floors = floors_of(&observed, rerun_of);
    let own = at_jobs(latest(observed));
    let fit = Fit::of(&own)?;
    let (errors, source) = match errors(&own) {
        own if own.len() >= enough_errors(COVERED_PER_JOB) => (own, EstimateSource::Own),
        _ => (repository_errors(runs, key), EstimateSource::Repository),
    };
    let margin = (!errors.is_empty()).then(|| quantile(errors, COVERED_PER_JOB).max(0.0))?;
    Some(JobModel {
        base: fit.base as u64,
        per_job: fit.per_job as u64,
        fitted_jobs: fit.jobs,
        margin_per_job: margin as u64,
        errors: source,
        floors,
    })
}

/// The floors `observed` leave a run that reruns the request whose first
/// run was `rerun_of`, if any: those of the stops that [raise](raises) it.
/// A floor lasts until a whole run of any request clears it, however many
/// runs follow.
fn floors_of(observed: &[Observed], rerun_of: Option<&ExecutionId>) -> Floors {
    let raising = |run: &&Observed| match run.observation {
        Observation::AtLeast(_) => raises(run.request.as_ref(), rerun_of),
        Observation::Exact(_) => true,
    };
    Floors::of((observed.iter().filter(raising)).map(|run| (run.jobs, run.observation)))
}

/// A run that recorded the jobs it ran, what it tells and the request it
/// ran for, where its record says.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct AtJobs {
    pub(super) jobs: u32,
    pub(super) observation: Observation,
    pub(super) request: Option<ExecutionId>,
}

/// The latest [`OBSERVED_RUNS`] of `observed`, the earliest first.
fn latest(mut observed: Vec<Observed>) -> Vec<Observed> {
    observed.drain(..observed.len().saturating_sub(OBSERVED_RUNS));
    observed
}

/// The runs of `observed` that recorded their jobs.
fn at_jobs(observed: Vec<Observed>) -> Vec<AtJobs> {
    (observed.into_iter())
        .filter_map(|run| {
            Some(AtJobs {
                jobs: run.jobs?.max(1),
                observation: run.observation,
                request: run.request,
            })
        })
        .collect()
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

/// How far each request missed, per job, the fit of the runs before its
/// runs, each request once, as [`once_per_request`] counts them. A run
/// past the most jobs that fit read is priced at its key's job cost
/// instead, and tells the fit nothing. A run that needed more than it
/// reached counts only where it reached past the fit.
pub(super) fn errors(runs: &[AtJobs]) -> Vec<f64> {
    let misses = (runs.iter().enumerate()).filter_map(|(at, run)| {
        let fit = Fit::of(&runs[..at]).filter(|fit| run.jobs <= fit.jobs)?;
        let predicted = fit.at(run.jobs);
        let reached = match run.observation {
            Observation::Exact(reached) => reached as f64,
            Observation::AtLeast(reached) if reached as f64 > predicted => reached as f64,
            Observation::AtLeast(_) => return None,
        };
        Some((
            run.request.as_ref(),
            (reached - predicted) / f64::from(run.jobs),
        ))
    });
    once_per_request(misses)
}

/// The errors of every key of the repository `key` borrows from, each
/// against its own runs.
fn repository_errors<R: Runs + ?Sized>(runs: &R, key: &RunKey) -> Vec<f64> {
    let mut keys: BTreeMap<(String, String), Vec<Observed>> = BTreeMap::new();
    for run in runs.observed(Scope::Fallback(key), Measure::Memory) {
        keys.entry(run.key.clone()).or_default().push(run);
    }
    (keys.into_values())
        .flat_map(|key| errors(&at_jobs(latest(key))))
        .collect()
}

#[cfg(test)]
mod tests;
