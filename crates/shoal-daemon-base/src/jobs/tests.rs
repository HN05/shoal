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
            JobStop::Overload(Load::Cpu),
            EndCause::Pressure {
                load: Load::Cpu,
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
        predicted_per_job: None,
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
