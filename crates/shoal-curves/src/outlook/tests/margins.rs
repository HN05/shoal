use super::*;
use crate::{outlook::margins::Margins, profile::PROFILE_STEP};

fn margins(earlier: &[Run]) -> Margins {
    follower(earlier).margins
}

#[test]
fn runs_that_differ_in_time_alone_teach_room_in_time_not_in_size() {
    let earlier: Vec<Run> = [10, 30, 14, 40, 18, 50, 12, 36, 22, 45]
        .map(|at| build(at, 40))
        .into();

    let learned = margins(&earlier);

    assert!(learned.timing > 0.0 && learned.size <= 0.05, "{learned:?}");
}

#[test]
fn runs_that_differ_in_size_alone_teach_room_in_size_not_in_time() {
    let sized = |percent: u64| {
        let gib = percent * GIB / 100;
        run(&[
            phase(10, 2 * gib, 8.0),
            phase(4, 6 * gib, 1.5),
            phase(20, gib, 4.0),
        ])
    };
    let earlier: Vec<Run> = [100, 103, 107, 112, 118, 125, 133, 142, 152, 163]
        .map(sized)
        .into();

    let learned = margins(&earlier);

    assert!(learned.size > 0.0, "{learned:?}");
    assert!(learned.timing <= 0.1, "{learned:?}");
}

#[test]
fn the_timing_of_a_step_spreads_with_the_time_until_it() {
    let earlier: Vec<Run> = [10, 30, 14, 40, 18, 50].map(|at| build(at, 40)).into();
    let outlook = expected(after(&earlier, &[]));

    let (near, far) = (outlook.timing(1, 2), outlook.timing(1, 20));

    let spread = |timing: Timing| timing.latest.unwrap() - timing.earliest;
    assert!(near.earliest <= PROFILE_STEP * 2 && near.latest.unwrap() > PROFILE_STEP * 2);
    assert!(spread(far) > spread(near), "{near:?} {far:?}");
}

#[test]
fn a_step_s_timing_is_when_the_high_amount_leaves_room_for_it() {
    let earlier = [run(&[
        phase(40, GIB, 4.0),
        phase(2, 6 * GIB, 1.0),
        phase(200, GIB, 2.0),
    ])];
    let peak = 20;
    for timing in [0.0, 0.1, 0.25, 0.5, 0.75, 1.0, 1.5] {
        let mut outlook = expected(after(&earlier, &[]));
        outlook.margins = Margins { timing, size: 0.0 };

        let high = outlook.demand(1).memory.high;
        let may_come = outlook.timing(1, peak);

        for step in 0..120 {
            let (from, until) = (PROFILE_STEP * step, PROFILE_STEP * (step + 1));
            assert_eq!(
                high.at(step as usize) == 6 * GIB,
                may_come.earliest < until && may_come.latest.is_none_or(|latest| from < latest),
                "step {step} of {may_come:?} at {timing}"
            );
        }
    }
}

#[test]
fn a_step_whose_room_lasts_to_the_end_of_the_evidence_may_come_at_any_time() {
    let mut outlook = expected(after(&[build(20, 40)], &[]));
    outlook.margins = Margins {
        timing: 1.0,
        size: 0.0,
    };

    assert_eq!(outlook.timing(1, 10).latest, None);
    assert_eq!(outlook.timing(1, 10_000).latest, None);
}

fn flat_then(first: u64, then: u64) -> Demand {
    let band = |profile: Profile| Band {
        likely: profile.clone(),
        high: profile,
    };
    Demand {
        memory: band(Profile::new(vec![first; 4], then)),
        millicores: Some(band(Profile::new(vec![2000; 4], 500))),
    }
}

#[test]
fn half_the_pace_puts_each_step_twice_as_far_ahead() {
    let half = Pace::of(Duration::from_secs(5), Duration::from_secs(10)).unwrap();

    let stretched = flat_then(4, 1).stretched(half).memory.high;

    assert_eq!((stretched.at(7), stretched.at(8)), (4, 1));
    assert_eq!(
        half.stretches(Duration::from_secs(30)),
        Duration::from_secs(60)
    );
}

#[test]
fn a_phase_that_begins_partway_through_a_step_counts_in_it() {
    let peak = Profile::new(vec![1, 9, 1, 1, 1, 1], 1);
    let demand = Demand {
        memory: Band {
            likely: peak.clone(),
            high: peak,
        },
        millicores: None,
    };
    let at_pace = |done: u64, wanted: u64| {
        let pace = Pace::of(Duration::from_secs(done), Duration::from_secs(wanted)).unwrap();
        let high = demand.stretched(pace).memory.high;
        [0, 1, 2, 3].map(|step| high.at(step))
    };

    // The peak lasts from 13 to 27 seconds, then from 7 to 13.
    assert_eq!(at_pace(3, 4), [1, 9, 9, 1]);
    assert_eq!(at_pace(3, 2), [9, 9, 1, 1]);
}

#[test]
fn a_pace_so_slow_that_nothing_ahead_changes_keeps_the_first_phase() {
    let slow = Pace::of(Duration::from_millis(1), Duration::from_secs(1000)).unwrap();

    let stretched = flat_then(1, 4).stretched(slow).memory.high;

    assert_eq!((stretched.at(0), stretched.at(100)), (1, 1));
    // What lies past the steps a profile tells apart holds from there on.
    assert_eq!(stretched.at(100_000), 4);
}

#[test]
fn no_progress_is_no_pace() {
    assert_eq!(Pace::of(Duration::ZERO, Duration::from_secs(1)), None);
    assert_eq!(Pace::of(Duration::from_secs(1), Duration::ZERO), None);
}

#[test]
fn a_run_that_waits_first_holds_its_memory_and_uses_no_cpu() {
    let deferred = flat_then(4, 1).deferred(PROFILE_STEP * 2, 3);

    let memory = deferred.memory.high;
    assert_eq!([0, 1, 2, 5, 6].map(|step| memory.at(step)), [3, 3, 4, 4, 1]);
    let cpu = deferred.millicores.unwrap().likely;
    assert_eq!([0, 1, 2, 6].map(|step| cpu.at(step)), [0, 0, 2000, 500]);
}
