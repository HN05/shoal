use std::time::Duration;

use shoal_daemon_base::run_usage::{JobModel, Jobs, RecordedJobCost};
use shoal_protocol::runs::{Estimate, EstimateSource, Margin, Tokens};

use super::*;

const GIB: u64 = 1 << 30;

/// A job estimated at 20 GiB, a GiB of it margin, whose jobs cost 2 GiB
/// each where it runs under a jobserver.
fn cost(under_jobserver: bool) -> JobCost {
    let estimate = Estimate {
        memory: 20 * GIB,
        source: EstimateSource::Own,
        margin: Some(Margin {
            memory: GIB,
            errors: EstimateSource::Own,
        }),
        duration: None,
    };
    let jobs = Jobs {
        job_cost: Some(RecordedJobCost {
            bytes: 2 * GIB,
            source: EstimateSource::Own,
        }),
        reads_fifo: Some(true),
        model: None,
        prediction: None,
    };
    JobCost {
        estimate: Some(estimate),
        jobs: under_jobserver.then_some(jobs),
        predicted_floor: None,
    }
}

fn job(age: Duration, cost: JobCost) -> Activity {
    Activity::Job {
        age,
        cost,
        memory: Some(GIB),
        outlasting: None,
    }
}

fn counted_memory((activity, _): (Activity, Option<CountedAt>)) -> Option<u64> {
    let Activity::Job { cost, .. } = activity else {
        panic!("{activity:?} is no job");
    };
    cost.memory()
}

#[test]
fn a_waiting_job_under_a_jobserver_counts_at_one_job() {
    assert_eq!(waiting_job_cost(cost(true)).memory(), Some(3 * GIB));
    let margin = waiting_job_cost(cost(true)).estimate.unwrap().margin;
    assert_eq!(margin, cost(true).estimate.unwrap().margin);
}

/// `cost(true)` whose runs fit a 4 GiB overhead and a GiB a job up to
/// eight jobs, with half a GiB of margin a job from its repository's misses.
fn fitted() -> JobCost {
    let mut cost = cost(true);
    cost.jobs = (cost.jobs).map(|jobs| Jobs {
        model: Some(JobModel {
            base: 4 * GIB,
            per_job: GIB,
            fitted_jobs: 8,
            margin_per_job: GIB / 2,
            errors: EstimateSource::Repository,
            floors: Default::default(),
        }),
        ..jobs
    });
    cost
}

fn counted_margin(activity: &Activity) -> Option<Margin> {
    let Activity::Job { cost, .. } = activity else {
        panic!("{activity:?} is no job");
    };
    cost.estimate.and_then(|estimate| estimate.margin)
}

#[test]
fn a_waiting_job_its_runs_fit_shows_the_margin_of_one_job() {
    let estimate = waiting_job_cost(fitted()).estimate.unwrap();

    assert_eq!(estimate.memory, 5 * GIB + GIB / 2);
    let margin = Margin {
        memory: GIB / 2,
        errors: EstimateSource::Repository,
    };
    assert_eq!(estimate.margin, Some(margin));
}

#[test]
fn a_running_job_its_runs_fit_counts_the_margin_of_its_jobs() {
    let controlled = Controlled {
        per_job: PerJob::of_job(&fitted(), 16).unwrap(),
        jobserver: true,
        granted: 3,
        reported: Tokens {
            granted: 3,
            circulating: 3,
            idle: 0,
        },
        at_start: 0,
        young_jobs: 0,
        using: GIB,
        ends_in: None,
    };

    let counted = counted(job(Duration::from_secs(600), fitted()), Some(&controlled));

    let margin = Margin {
        memory: 2 * GIB,
        errors: EstimateSource::Repository,
    };
    assert_eq!(counted_margin(&counted.0), Some(margin));
    assert_eq!(counted_memory(counted), Some(8 * GIB + 2 * GIB));
}

#[test]
fn a_waiting_job_without_a_jobserver_counts_at_its_whole_estimate() {
    assert_eq!(waiting_job_cost(cost(false)).memory(), Some(20 * GIB));
}

#[test]
fn a_job_under_a_jobserver_counts_by_the_jobs_it_was_granted() {
    let per_job = PerJob::of_job(&cost(true), 16).unwrap();
    let controlled = Controlled {
        per_job,
        jobserver: true,
        granted: 3,
        reported: Tokens {
            granted: 3,
            circulating: 3,
            idle: 0,
        },
        at_start: 0,
        young_jobs: 0,
        using: GIB,
        ends_in: None,
    };
    let running = job(Duration::from_secs(90), cost(true));
    let counted = counted(running, Some(&controlled));
    assert_eq!(counted.1, Some(CountedAt::Jobs { jobs: 4 }));
    assert_eq!(counted_memory(counted), Some(9 * GIB));
}

#[test]
fn a_job_starting_under_a_jobserver_counts_at_one_job() {
    let starting = counted(job(Duration::ZERO, cost(true)), None);
    assert_eq!(starting.1, Some(CountedAt::Jobs { jobs: 1 }));
    assert_eq!(counted_memory(starting), Some(3 * GIB));
}

#[test]
fn a_running_job_the_daemon_has_not_heard_from_counts_at_its_whole_estimate() {
    let unreported = counted(job(Duration::from_secs(90), cost(true)), None);
    assert_eq!(unreported.1, None, "as its runner counts it");
    assert_eq!(counted_memory(unreported), Some(20 * GIB));
    let uncontrolled = counted(job(Duration::ZERO, cost(false)), None);
    assert_eq!(uncontrolled.1, None, "as its runner counts it");
    assert_eq!(counted_memory(uncontrolled), Some(20 * GIB));
}

#[test]
fn a_job_without_an_estimate_counts_at_an_agents_start() {
    let unestimated = JobCost {
        estimate: None,
        ..cost(false)
    };
    let (_, at) = counted(job(Duration::from_secs(90), unestimated), None);
    assert_eq!(at, Some(CountedAt::AgentStart));
}

#[test]
fn a_reported_job_whose_runs_ran_one_job_counts_at_its_prediction() {
    let mut cost = cost(true);
    cost.jobs = (cost.jobs).map(|jobs| Jobs {
        reads_fifo: Some(false),
        ..jobs
    });
    assert_eq!(PerJob::of_job(&cost, 16).unwrap().at_least, 20 * GIB);
    let prediction = shoal_curves::Prediction {
        per_unit: GIB,
        neighbours: 3,
        missed_by: None,
    };
    let predicted = cost.predicted(Some(prediction));
    assert_eq!(predicted.memory(), Some(20 * GIB), "until its jobs report");
    assert_eq!(PerJob::of_job(&predicted, 16).unwrap().at_least, 2 * GIB);
}

#[test]
fn a_reported_job_counts_with_its_prediction_margin() {
    let prediction = shoal_curves::Prediction {
        per_unit: GIB,
        neighbours: 3,
        missed_by: Some(GIB / 4),
    };
    let predicted = cost(true).predicted(Some(prediction));
    let controlled = Controlled {
        per_job: PerJob::of_job(&predicted, 16).unwrap(),
        jobserver: true,
        granted: 3,
        reported: Tokens {
            granted: 3,
            circulating: 3,
            idle: 0,
        },
        at_start: 0,
        young_jobs: 0,
        using: GIB,
        ends_in: None,
    };
    let running = job(Duration::from_secs(90), predicted);
    let (Activity::Job { cost, .. }, _) = counted(running, Some(&controlled)) else {
        panic!("a job counts as a job");
    };
    assert_eq!(cost.memory(), Some(4 * GIB + GIB / 4));
    let margin = cost.estimate.and_then(|estimate| estimate.margin);
    assert_eq!(margin.map(|margin| margin.memory), Some(GIB / 4));
}
