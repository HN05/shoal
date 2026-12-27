use shoal_curves::{Curve, FifoUse, READ_STEP, Recording};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::{CommandKey, Estimate, EstimateSource, Margin, Tokens};

use super::super::{AgentQueue, JobserverKnown, Measured, MeasuredKind};
use super::*;
use crate::queue::concurrency::PerJob;

const GIB: u64 = 1 << 30;

/// A build at `jobs` jobs that peaks at 8 GiB a job while it compiles,
/// then runs its tests at 1 GiB a job.
const BUILD: [u64; 10] = [1, 2, 8, 8, 8, 1, 1, 1, 1, 1];

fn reading(step: usize, per_job: u64, jobs: Option<u32>) -> Reading {
    Reading {
        at: READ_STEP * u32::try_from(step).unwrap(),
        memory: per_job * GIB * u64::from(jobs.unwrap_or(1)),
        cpu: None,
        concurrency: jobs,
        programs: Programs::new(),
        fifo: FifoUse::Unknown,
    }
}

fn curve(jobs: Option<u32>) -> Curve {
    let mut recording = Recording::new(READ_STEP);
    for (step, per_job) in BUILD.into_iter().enumerate() {
        recording.record(reading(step, per_job, jobs));
    }
    recording.curve()
}

/// A forecast against three runs of the build that has followed a run of
/// it through `steps`, at `jobs` jobs.
fn forecast(steps: usize, jobs: Option<u32>) -> Forecast {
    forecast_missed_by(steps, jobs, None)
}

/// A forecast as [`forecast`] makes, where its key's predictions miss by
/// `missed_by`.
fn forecast_missed_by(steps: usize, jobs: Option<u32>, missed_by: Option<u64>) -> Forecast {
    let earlier = [curve(jobs), curve(jobs), curve(jobs)];
    let mut forecast = Forecast::new(&earlier, missed_by, Default::default());
    for (step, per_job) in BUILD.into_iter().enumerate().take(steps + 1) {
        forecast.record(reading(step, per_job, jobs));
    }
    forecast
}

/// A command estimated at 10 GiB, 2 of them its margin.
fn measured(per_job: Option<PerJob>) -> Measured {
    let margin = Margin {
        memory: 2 * GIB,
        errors: EstimateSource::Own,
    };
    Measured {
        kind: MeasuredKind::Command(CommandKey::Named("build".into())),
        estimate: Some(Estimate {
            memory: 10 * GIB,
            source: EstimateSource::Own,
            margin: Some(margin),
            duration: None,
        }),
        per_job,
        needs: Default::default(),
        exclusive: Vec::new(),
    }
}

#[test]
fn a_command_past_its_predicted_peak_counts_at_its_predicted_rest() {
    let queue = AgentQueue::default();
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured(None), false, |_| {});
    admission.forecasts_with(forecast(7, None));
    let [waiting] = queue.waiting_oneshots().try_into().ok().unwrap();
    assert_eq!(
        waiting.weight,
        Some(10 * GIB),
        "a waiting run is predicted nothing"
    );
    admission.admit_now();
    let [running] = queue.running_measured().try_into().ok().unwrap();
    assert_eq!(running.expected, GIB + 2 * GIB);
    assert_eq!(admission.kept().estimate, Some(10 * GIB));
}

#[test]
fn a_command_whose_key_predictions_missed_little_counts_with_that_margin() {
    let queue = AgentQueue::default();
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured(None), false, |_| {});
    admission.forecasts_with(forecast_missed_by(7, None, Some(GIB / 4)));
    admission.admit_now();
    let [running] = queue.running_measured().try_into().ok().unwrap();
    assert_eq!(running.expected, GIB + GIB / 4);
    assert_eq!(running.margin, GIB / 4);
}

#[test]
fn a_command_capped_at_its_estimate_counts_only_the_rest_as_margin() {
    let queue = AgentQueue::default();
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured(None), false, |_| {});
    admission.forecasts_with(forecast_missed_by(7, None, Some(12 * GIB)));
    admission.admit_now();
    let [running] = queue.running_measured().try_into().ok().unwrap();
    assert_eq!(running.expected, 10 * GIB);
    assert_eq!(running.margin, 9 * GIB);
}

#[test]
fn a_command_without_a_prediction_counts_at_its_estimate() {
    let queue = AgentQueue::default();
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured(None), false, |_| {});
    admission.forecasts_with(forecast(1, None));
    admission.admit_now();
    assert_eq!(queue.running_measured()[0].expected, 10 * GIB);
}

#[test]
fn a_controlled_command_costs_each_job_what_its_prediction_says() {
    let queue = AgentQueue::default();
    let repository: RepositoryId = "repo".into();
    let per_job = PerJob::flat(8 * GIB, 2 * GIB, 0);
    let admission =
        queue.request_measured(&repository, None, measured(Some(per_job)), false, |_| {});
    admission.grants_with(JobserverKnown::Offered, |_| {});
    admission.forecasts_with(forecast(7, Some(4)));
    admission.admit_now();
    let tokens = Tokens {
        granted: 3,
        circulating: 3,
        idle: 0,
    };
    admission.tokens(tokens);
    let [(_, controlled)] = queue.controlled_runs().try_into().ok().unwrap();
    // Each of its three jobs at the 1 GiB its prediction says, not 8, with
    // its 2 GiB margin.
    assert_eq!(controlled.per_job.expected(3, 0, 0), 3 * GIB + 2 * GIB);
}

#[test]
fn a_command_keeps_how_far_its_final_samples_used_more_than_its_prediction() {
    let queue = AgentQueue::default();
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured(None), false, |_| {});
    admission.forecasts_with(forecast(7, None));
    admission.admit_now();
    assert_eq!(admission.kept().shortfall, Some(0));
    admission.ended_with(&late_peak());
    assert_eq!(admission.kept().shortfall, Some(2 * GIB));
}

/// The build's curve whose last step but one peaks at 3 GiB.
fn late_peak() -> Curve {
    let mut recording = Recording::new(READ_STEP);
    for (step, per_job) in BUILD.into_iter().enumerate() {
        let per_job = if step == 8 { 3 } else { per_job };
        recording.record(reading(step, per_job, None));
    }
    recording.curve()
}

#[test]
fn a_command_keeps_how_far_it_used_more_than_its_prediction() {
    let queue = AgentQueue::default();
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured(None), false, |_| {});
    let mut forecast = forecast(7, None);
    forecast.record(reading(8, 3, None));
    forecast.record(reading(9, 1, None));
    admission.forecasts_with(forecast);
    admission.admit_now();
    assert_eq!(admission.kept().shortfall, Some(2 * GIB));
}
