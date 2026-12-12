use shoal_curves::{READ_STEP, Reading, Recording};

use super::*;

/// A run's curve of one read for each of `steps`, a step's memory with the
/// jobs it ran, none where Shoal gave it no concurrency.
fn curve(steps: &[(u64, Option<u32>)]) -> Curve {
    let mut recording = Recording::new(READ_STEP);
    for (at, (memory, concurrency)) in (0..).zip(steps) {
        recording.record(Reading {
            at: READ_STEP * at,
            memory: *memory,
            cpu: None,
            concurrency: *concurrency,
            programs: Default::default(),
        });
    }
    recording.curve()
}

#[test]
fn a_job_costs_the_most_a_job_of_the_key_s_runs_held() {
    let runs = [
        curve(&[(800, Some(1)), (3000, Some(6))]),
        curve(&[(1200, Some(2))]),
    ];
    let own: Vec<&Curve> = runs.iter().collect();
    let jobs = jobs_of(&own, std::iter::empty());
    let cost = RecordedJobCost {
        bytes: 800,
        source: EstimateSource::Own,
    };
    assert_eq!(jobs.job_cost, Some(cost));
    assert_eq!(jobs.ever_ran_two_jobs, Some(true));
}

#[test]
fn a_key_without_jobs_of_its_own_takes_its_repository_s_cost() {
    let own = curve(&[(500, None)]);
    let repository = [curve(&[(2000, Some(4))])];
    let jobs = jobs_of(&[&own], repository.iter());
    let cost = RecordedJobCost {
        bytes: 500,
        source: EstimateSource::Repository,
    };
    assert_eq!(jobs.job_cost, Some(cost));
    assert_eq!(jobs.ever_ran_two_jobs, None);
}

#[test]
fn a_key_whose_runs_ran_one_job_at_most_took_no_tokens() {
    let own = curve(&[(500, Some(1)), (700, Some(1))]);
    let jobs = jobs_of(&[&own], std::iter::empty());
    assert_eq!(jobs.ever_ran_two_jobs, Some(false));
}
