use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    model::QueuedJob,
    runs::{Estimate, EstimateSource},
};
use shoal_store::State;

use super::{
    RunKey,
    calibration::{Measure, Ran},
    estimates::{self, Observed, Runs, Scope, key_history, stored::Stored},
};

/// What a run of the CI job `job` in `repository` is expected to use, as
/// [`super::expected_memory`] says, with the lower bound `job` carries as
/// the latest of its runs: a run that reached it before protection stopped
/// it, as such a stop here would count. A bound no higher than the one its
/// own runs set adds nothing. A job no runs here estimate counts at the
/// higher of its bound and its own floor.
pub fn expected_job_memory(
    state: &State,
    repository: &RepositoryId,
    job: &QueuedJob,
) -> Option<Estimate> {
    job_estimate(&Stored { state, repository }, job)
}

/// What a run of `job` is expected to use, from `runs`, as
/// [`expected_job_memory`] says. Where no runs here make up a margin, a job
/// that carries a bound counts at its floor alone, the higher of that bound
/// and the floor its own stops set, so it starts only where that fits.
pub(super) fn job_estimate<R: Runs + ?Sized>(runs: &R, job: &QueuedJob) -> Option<Estimate> {
    let key = RunKey::ci_job(job);
    let runs = bounded(runs, &key, job.lower_bound);
    let estimate = estimates::estimate(&runs, &key);
    estimate.or_else(|| {
        job.lower_bound?;
        let floor = key_history(&runs, &key, Measure::Memory).floor()?;
        Some(at_bound(floor as u64))
    })
}

/// An estimate of `bound` bytes, which no runs here made up.
fn at_bound(bound: u64) -> Estimate {
    Estimate {
        memory: bound,
        source: EstimateSource::Own,
        margin: None,
        duration: None,
    }
}

/// The bytes a run of the CI job `job` in `repository` needs at least once
/// protection stopped a run of it here that reached `peak`: the floor its
/// runs set with that run as their latest, after the lower bound `job`
/// carries. The stopped run counts as a stop does in its estimate. None
/// where nothing says it needs more than it reached.
pub fn lower_bound_after_stop(
    state: &State,
    repository: &RepositoryId,
    job: &QueuedJob,
    peak: u64,
) -> Option<u64> {
    bound_after_stop(&Stored { state, repository }, job, peak)
}

/// What a run of `job` needs at least once protection stopped one that
/// reached `peak`, from `runs`, as [`lower_bound_after_stop`] says.
pub(super) fn bound_after_stop<R: Runs + ?Sized>(
    runs: &R,
    job: &QueuedJob,
    peak: u64,
) -> Option<u64> {
    let key = RunKey::ci_job(job);
    let runs = bounded(runs, &key, job.lower_bound);
    let admitted = estimates::estimate(&runs, &key).map(|estimate| estimate.memory);
    let stopped = Latest {
        runs: &runs,
        key: &key,
        ran: Some(stopped_run(peak, admitted)),
    };
    let floor = key_history(&stopped, &key, Measure::Memory).floor()?;
    Some(floor as u64)
}

/// The runs of `runs` with `bound` as the latest of `key`'s, where it is
/// higher than the floor `key`'s own runs set.
fn bounded<'a, R: Runs + ?Sized>(
    runs: &'a R,
    key: &'a RunKey,
    bound: Option<u64>,
) -> Latest<'a, R> {
    let own = key_history(runs, key, Measure::Memory).floor();
    let raises = |bound: &u64| own.is_none_or(|own| *bound as f64 > own);
    Latest {
        runs,
        key,
        ran: bound.filter(raises).map(|bound| stopped_run(bound, None)),
    }
}

/// A run that protection stopped once it reached `peak`, admitted at
/// `admitted`.
fn stopped_run(peak: u64, admitted: Option<u64>) -> Ran {
    Ran {
        peak,
        estimate: admitted,
        active: None,
        whole: false,
        oom_killed: false,
        jobs: None,
    }
}

/// The runs of `runs`, with `ran` as the latest of `key`'s, if any.
struct Latest<'a, R: ?Sized> {
    runs: &'a R,
    key: &'a RunKey,
    ran: Option<Ran>,
}

impl<R: Runs + ?Sized> Runs for Latest<'_, R> {
    fn observed(&self, scope: Scope<'_>, measure: Measure) -> Vec<Observed> {
        let holds = scope.holds(self.key);
        let mut observed = self.runs.observed(scope, measure);
        let latest = self.ran.filter(|_| holds);
        let observation = latest.and_then(|ran| Some((measure.observe(ran)?, ran.jobs)));
        observed.extend(observation.map(|(observation, jobs)| Observed {
            key: (
                self.key.kind().as_str().to_owned(),
                self.key.stored().text(),
            ),
            observation,
            jobs,
        }));
        observed
    }
}

#[cfg(test)]
mod tests;
