use super::*;

/// A job's stop names the cause its runner's agent stop records, so the
/// rerun says what cut the job off.
#[test]
fn a_jobs_stop_names_the_cause_of_its_runners_stop() {
    for (stop, cause) in [
        (JobStop::Stop, EndCause::UserStop),
        (JobStop::Overrun, EndCause::JobRunFinished),
        (
            JobStop::DiskSpace {
                path: "/state".into(),
                free_bytes: 0,
                stop_gib: 2,
                resume_gib: 5,
            },
            EndCause::DiskSpace {
                path: "/state".into(),
                free_bytes: 0,
                stop_gib: 2,
                resume_gib: 5,
            },
        ),
        (
            JobStop::Overload(Load::Memory),
            EndCause::Pressure {
                load: Load::Memory,
                reading: None,
            },
        ),
        (
            JobStop::Signal(SessionSignal::Terminate),
            EndCause::Signal(SessionEnd {
                signal: EndingSignal::Terminate,
                reached: SignalTarget::Wrapper,
            }),
        ),
    ] {
        assert_eq!(stop.clone().cause(), cause, "{stop:?}");
    }
}

const GIB: u64 = 1 << 30;

/// A job estimated at 10 GiB, 2 of them its margin, whose runs ran jobs of
/// up to 4 GiB under a jobserver where `jobserver` says so.
fn estimated(jobserver: bool) -> JobCost {
    let margin = shoal_protocol::runs::Margin {
        memory: 2 * GIB,
        errors: shoal_protocol::runs::EstimateSource::Own,
    };
    let jobs = crate::run_usage::Jobs {
        job_cost: Some(crate::run_usage::RecordedJobCost {
            bytes: 4 * GIB,
            source: shoal_protocol::runs::EstimateSource::Own,
        }),
        reads_fifo: Some(true),
        model: None,
        prediction: None,
    };
    JobCost {
        estimate: Some(shoal_protocol::runs::Estimate {
            memory: 10 * GIB,
            source: shoal_protocol::runs::EstimateSource::Own,
            margin: Some(margin),
            duration: None,
        }),
        jobs: jobserver.then_some(jobs),
        predicted_floor: None,
    }
}

const PREDICTION: shoal_curves::Prediction = shoal_curves::Prediction {
    per_unit: GIB,
    neighbours: 3,
    missed_by: None,
};

#[test]
fn a_predicted_job_without_a_jobserver_counts_at_its_prediction_with_its_margin() {
    let predicted = estimated(false).predicted(Some(PREDICTION));
    assert_eq!(predicted.memory(), Some(3 * GIB));
}

#[test]
fn a_predicted_job_under_a_jobserver_keeps_its_whole_estimate_and_costs_each_job_less() {
    let predicted = estimated(true).predicted(Some(PREDICTION));
    assert_eq!(
        predicted.memory(),
        Some(10 * GIB),
        "until its wrapper reports its jobs, as after a daemon restart"
    );
    let job_cost = predicted.jobs.and_then(|jobs| jobs.job_cost);
    assert_eq!(job_cost.map(|cost| cost.bytes), Some(GIB));
}

const MISSED_BY_HALF_A_GIB: shoal_curves::Prediction = shoal_curves::Prediction {
    missed_by: Some(GIB / 2),
    ..PREDICTION
};

fn margin(cost: JobCost) -> Option<u64> {
    (cost.estimate)
        .and_then(|estimate| estimate.margin)
        .map(|margin| margin.memory)
}

#[test]
fn a_job_whose_key_predictions_missed_little_counts_with_that_margin() {
    let predicted = estimated(false).predicted(Some(MISSED_BY_HALF_A_GIB));
    assert_eq!(predicted.memory(), Some(GIB + GIB / 2));
    assert_eq!(margin(predicted), Some(GIB / 2));
}

#[test]
fn a_job_under_a_jobserver_whose_key_predictions_missed_little_adds_that_margin() {
    let predicted = estimated(true).predicted(Some(MISSED_BY_HALF_A_GIB));
    assert_eq!(predicted.predicted_floor, Some(GIB + GIB / 2));
    let prediction = predicted.jobs.and_then(|jobs| jobs.prediction);
    assert_eq!(
        prediction.map(|prediction| prediction.margin(2 * GIB)),
        Some(GIB / 2)
    );
}

const MISSED_BY_MORE_THAN_THE_ESTIMATE: shoal_curves::Prediction = shoal_curves::Prediction {
    missed_by: Some(12 * GIB),
    ..PREDICTION
};

#[test]
fn a_job_capped_at_its_estimate_counts_only_the_rest_as_margin() {
    let predicted = estimated(false).predicted(Some(MISSED_BY_MORE_THAN_THE_ESTIMATE));
    assert_eq!(predicted.memory(), Some(10 * GIB));
    assert_eq!(margin(predicted), Some(9 * GIB));
}
