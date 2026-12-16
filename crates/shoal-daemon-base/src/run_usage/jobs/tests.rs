use shoal_curves::{FifoUse, READ_STEP, Reading, Recording};

use super::*;
use FifoUse::{Ignored, Read, Unknown};

/// A run's curve of one read for each of `steps`, a step's memory with the
/// jobs it ran, none where Shoal gave it no concurrency, and what it showed
/// of the fifo.
fn curve(steps: &[(u64, Option<u32>, FifoUse)]) -> Curve {
    let mut recording = Recording::new(READ_STEP);
    for (at, (memory, concurrency, fifo)) in (0..).zip(steps) {
        recording.record(Reading {
            at: READ_STEP * at,
            memory: *memory,
            cpu: None,
            concurrency: *concurrency,
            programs: Default::default(),
            fifo: *fifo,
        });
    }
    recording.curve()
}

#[test]
fn a_job_costs_the_most_a_job_of_the_key_s_runs_held() {
    let runs = [
        curve(&[(800, Some(1), Ignored), (3000, Some(6), Read)]),
        curve(&[(1200, Some(2), Read)]),
    ];
    let own: Vec<&Curve> = runs.iter().collect();
    let jobs = jobs_of(&own, std::iter::empty());
    let cost = RecordedJobCost {
        bytes: 800,
        source: EstimateSource::Own,
    };
    assert_eq!(jobs.job_cost, Some(cost));
    assert_eq!(jobs.reads_fifo, Some(true));
}

#[test]
fn a_key_without_jobs_of_its_own_takes_its_repository_s_cost() {
    let own = curve(&[(500, None, Unknown)]);
    let repository = [curve(&[(2000, Some(4), Read)])];
    let jobs = jobs_of(&[&own], repository.iter());
    let cost = RecordedJobCost {
        bytes: 500,
        source: EstimateSource::Repository,
    };
    assert_eq!(jobs.job_cost, Some(cost));
    assert_eq!(jobs.reads_fifo, None);
}

#[test]
fn a_key_reads_no_fifo_only_where_a_token_waited_untaken_and_none_was_taken() {
    let reads_fifo = |runs: &[Curve]| {
        let own: Vec<&Curve> = runs.iter().collect();
        jobs_of(&own, std::iter::empty()).reads_fifo
    };
    let ignored = curve(&[(500, Some(4), Unknown), (700, Some(4), Ignored)]);
    assert_eq!(reads_fifo(std::slice::from_ref(&ignored)), Some(false));
    let read = curve(&[(900, Some(2), Read)]);
    assert_eq!(reads_fifo(&[ignored, read]), Some(true));
    let unoffered = curve(&[(500, Some(4), Unknown)]);
    assert_eq!(reads_fifo(&[unoffered]), None, "no token waited to show it");
}
