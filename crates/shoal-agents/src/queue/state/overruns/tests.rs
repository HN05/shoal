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

fn run(id: &str, ends_in: Option<u64>, gib: u64) -> Run {
    Run {
        id: id.into(),
        ends_in: ends_in.map(minutes),
        active: minutes(10),
        stop_frees: gib * GIB,
        pause_frees: None,
        kept: Share::NONE,
        pause_risk: Share::NONE,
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
