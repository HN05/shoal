use super::*;
use std::time::Duration;

const GIB: u64 = 1 << 30;

fn minutes(minutes: u64) -> Duration {
    Duration::from_secs(minutes * 60)
}

fn ending(minutes_left: u64, gib: u64) -> Ending {
    Ending {
        ends_in: minutes(minutes_left),
        frees: gib * GIB,
    }
}

#[test]
fn a_passed_jobs_end_draws_nearer_and_goes_once_it_passed() {
    let at = Instant::now();
    let passed = Passed {
        at: Some(at),
        jobs: vec![ending(1, 2), ending(5, 4)],
        shedding: false,
    };

    assert_eq!(aged(&passed, at + minutes(2)), [ending(3, 4)]);
}

#[test]
fn a_pass_older_than_two_sweeps_counts_no_ends_or_shedding() {
    let at = Instant::now();
    let passed = Passed {
        at: Some(at),
        jobs: vec![ending(5, 4)],
        shedding: true,
    };

    let stale = standing(passed.clone(), at + PASSED_LASTS + Duration::from_secs(1));
    assert!(stale.jobs.is_empty() && !stale.shedding, "{stale:?}");
    assert_eq!(standing(passed, at + PASSED_LASTS).jobs, [ending(5, 4)]);
}

fn run(id: &str, ends_in: Option<u64>, gib: u64) -> Run {
    Run {
        id: id.into(),
        ends_in: ends_in.map(minutes),
        active: minutes(10),
        stop_frees: gib * GIB,
        pause_frees: None,
        kept: Share::NONE,
        pause_limit: PAUSE_LIMIT,
    }
}

#[test]
fn runs_outside_the_candidates_count_by_their_predicted_ends() {
    let weighed = Weighed {
        runs: vec![
            run("own", None, 3),
            run("other", Some(2), 1),
            run("open", None, 5),
        ],
        jobs: vec![ending(4, 6)],
        shedding: false,
    };

    let (runs, others) = weighed.among(&["own".into()]);

    assert_eq!(runs, [run("own", None, 3)]);
    assert_eq!(others, [ending(2, 1), ending(4, 6)]);
}

/// A CI job predicted to take 10 minutes, 4 of them gone, reserving 8 GiB
/// and holding `memory`, `outlasting` of it in swap and page cache.
fn job(memory: Option<u64>, outlasting: Option<u64>) -> Activity {
    use shoal_protocol::runs::{EstimateSource, ExpectedDuration};
    let mut cost = shoal_daemon_base::jobs::JobCost::counted_at(8 * GIB);
    if let Some(estimate) = cost.estimate.as_mut() {
        estimate.duration = Some(ExpectedDuration {
            seconds: 600,
            margin: 0,
            source: EstimateSource::Own,
            errors: EstimateSource::Own,
        });
    }
    Activity::Job {
        age: minutes(4),
        cost,
        memory,
        outlasting,
    }
}

#[test]
fn a_jobs_end_frees_what_it_holds_in_ram_not_its_reservation() {
    let freed = job_ending(&job(Some(3 * GIB), Some(GIB)), 0);

    assert_eq!(freed, Some(ending(6, 2)));
    assert_eq!(job_ending(&job(None, None), 0), None);
    assert_eq!(job_ending(&job(Some(3 * GIB), None), 0), None);
}

#[test]
fn a_commands_stop_and_pause_leave_its_page_cache_out() {
    let run = RunningMeasured {
        id: "command".into(),
        repository: "repo".into(),
        space: Some("space".into()),
        running_for: minutes(1),
        active: minutes(1),
        runs_for: None,
        using: 5 * GIB,
        expected: 5 * GIB,
        margin: 0,
        swapped: 0,
        cached: 2 * GIB,
        pause: crate::queue::state::PauseState::Running,
        backfilled: false,
        by_hand: false,
        interruptions: Default::default(),
        rest: None,
    };
    let hold = CommandHold {
        resident: 5 * GIB,
        pausable: true,
    };

    let weighed = weighed_run(run, hold, 16 * GIB);

    assert_eq!(weighed.stop_frees, 3 * GIB);
    assert_eq!(weighed.pause_frees, Some(3 * GIB));
}
