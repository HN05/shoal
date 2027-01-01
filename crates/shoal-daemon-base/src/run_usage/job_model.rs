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

const FITTED_RUNS: usize = 3;

pub const COVERED_PER_JOB: f64 = 0.95;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobModel {
    pub base: u64,
    pub per_job: u64,
    pub fitted_jobs: u32,
    pub margin_per_job: u64,
    pub errors: EstimateSource,
    pub floors: Floors,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JobFloor {
    pub jobs: u32,
    pub bytes: u64,
}

impl JobModel {
    pub fn fitted(&self, jobs: u32) -> u64 {
        let jobs = u64::from(jobs.min(self.fitted_jobs));
        (self.base).saturating_add(self.per_job.saturating_mul(jobs))
    }

    pub fn central(&self, jobs: u32, job_cost: u64) -> u64 {
        let past = u64::from(jobs.saturating_sub(self.fitted_jobs));
        (self.fitted(jobs)).saturating_add(job_cost.saturating_mul(past))
    }

    pub fn margin(&self, jobs: u32) -> u64 {
        self.margin_per_job.saturating_mul(u64::from(jobs.max(1)))
    }

    pub fn counted(&self, jobs: u32, job_cost: u64) -> u64 {
        let predicted = self
            .central(jobs, job_cost)
            .saturating_add(self.margin(jobs));
        predicted.max(self.floors.at(jobs))
    }
}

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

fn floors_of(observed: &[Observed], rerun_of: Option<&ExecutionId>) -> Floors {
    let raising = |run: &&Observed| match run.observation {
        Observation::AtLeast(_) => raises(run.request.as_ref(), rerun_of),
        Observation::Exact(_) => true,
    };
    Floors::of((observed.iter().filter(raising)).map(|run| (run.jobs, run.observation)))
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct AtJobs {
    pub(super) jobs: u32,
    pub(super) observation: Observation,
    pub(super) request: Option<ExecutionId>,
}

fn latest(mut observed: Vec<Observed>) -> Vec<Observed> {
    observed.drain(..observed.len().saturating_sub(OBSERVED_RUNS));
    observed
}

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

/// The median of the slopes between each two runs at different jobs sets the
/// cost per job, so one run far from the rest moves it little.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fit {
    pub(super) base: f64,
    pub(super) per_job: f64,
    pub(super) jobs: u32,
}

impl Fit {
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

fn latest_whole(runs: &[AtJobs]) -> Vec<(u32, f64)> {
    (runs.iter().rev())
        .filter_map(|run| Some((run.jobs, run.observation.exact()?)))
        .take(CENTRAL_RUNS)
        .collect()
}

fn well_run(whole: Vec<(u32, f64)>) -> Vec<(u32, f64)> {
    let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
    for (jobs, _) in &whole {
        *counts.entry(*jobs).or_default() += 1;
    }
    (whole.into_iter())
        .filter(|(jobs, _)| counts[jobs] >= FITTED_RUNS)
        .collect()
}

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
