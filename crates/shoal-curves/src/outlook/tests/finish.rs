use super::*;

fn within(outlook: &Expected, jobs: u32, budget: Duration) -> Chance {
    outlook.finish(jobs).within(budget)
}

fn known(chance: Chance) -> f64 {
    assert!(
        chance.at_most - chance.at_least < 0.05,
        "{chance:?} leaves much unknown"
    );
    chance.at_least
}

#[test]
fn the_chance_to_finish_grows_as_a_run_gets_on() {
    let earlier = vec![build(10, 40); 5];
    let [compiles, links, tests] = build_phases(10, 30);
    let budget = READ_STEP * 15;

    let waiting = expected(after(&earlier, &[]));
    let compiling = expected(after(&earlier, &[compiles]));
    let testing = expected(after(&earlier, &[compiles, links, tests]));

    assert_eq!(known(within(&waiting, 1, budget)), 0.0);
    assert!(known(within(&compiling, 1, budget)) < 0.05);
    assert!(known(within(&testing, 1, budget)) > 0.9);
}

#[test]
fn one_earlier_run_tells_when_a_run_ends_and_none_tells_nothing() {
    let once = expected(after(&[build(10, 20)], &[]));
    let length = READ_STEP * 34;
    assert_eq!(once.finish(1).by(HIGH), Some(length));
    let just_before = within(&once, 1, length - Duration::from_secs(1));
    assert_eq!((just_before.at_least, just_before.at_most), (0.0, 0.0));

    let alone = expected(after(&[], &[phase(30, 2 * GIB, 1.0)]));
    let chance = within(&alone, 1, READ_STEP * 1000);
    assert_eq!((chance.at_least, chance.at_most), (0.0, 1.0));
    assert_eq!(alone.finish(1).by(0.01), None);
}

#[test]
fn a_run_past_its_previous_estimate_is_expected_to_end_as_those_that_got_as_far() {
    let short = run(&[phase(10, GIB, 2.0)]);
    let long = run(&[phase(10, GIB, 2.0), phase(60, 3 * GIB, 2.0)]);
    let earlier = [vec![short; 4], vec![long; 2]].concat();
    let waiting = expected(after(&earlier, &[])).finish(1);
    assert_eq!(waiting.by(LIKELY), Some(READ_STEP * 10));

    let so_far = [phase(10, GIB, 2.0), phase(10, 3 * GIB, 2.0)];
    let overrun = expected(after(&earlier, &so_far));

    assert!(known(within(&overrun, 1, READ_STEP * 10)) < 0.1);
    assert!(known(within(&overrun, 1, READ_STEP * 70)) > 0.9);
}

#[test]
fn a_run_past_every_earlier_end_may_end_at_any_time() {
    let earlier = vec![run(&[phase(10, GIB, 2.0)]); 6];
    let so_far = [phase(10, GIB, 2.0), phase(20, 20 * GIB, 2.0)];

    let overrun = within(&expected(after(&earlier, &so_far)), 1, READ_STEP * 1000);

    assert!(overrun.at_least < 0.1, "{overrun:?}");
    assert!(overrun.at_most > 0.99, "{overrun:?}");
}

#[test]
fn an_interrupted_overrun_leaves_the_time_past_it_unknown() {
    let mut earlier = vec![run(&[phase(10, GIB, 2.0)]); 6];
    earlier.push(run(&[phase(180, GIB, 2.0)]).interrupted());

    let running = expected(after(&earlier, &[phase(40, GIB, 2.0)]));

    // It got to 180 steps, and this one is at 40.
    let before = within(&running, 1, READ_STEP * 100);
    let past = within(&running, 1, READ_STEP * 200);
    assert!(before.at_most < 0.6, "{before:?}");
    assert!(past.at_least < 0.1 && past.at_most > 0.99, "{past:?}");
}

#[test]
fn jobs_that_earlier_runs_compared_move_the_whole_forecast() {
    let earlier = [4, 8, 4, 8, 4, 8].map(parallel);
    let outlook = expected(after(&earlier, &[phase(10, 4 * GIB, 4.0).at_jobs(4)]));

    let (four, eight) = (outlook.finish(4), outlook.finish(8));

    for budget in (0..100).map(|steps| READ_STEP * steps) {
        assert_eq!(four.within(budget * 2), eight.within(budget));
    }
}

#[test]
fn jobs_no_earlier_run_compared_leave_the_time_between_unknown() {
    let outlook = expected(after(&[parallel(4), parallel(4), parallel(4)], &[]));
    let length = READ_STEP * 80;
    let bounds = |jobs: u32, budget: Duration| {
        let chance = within(&outlook, jobs, budget);
        (chance.at_least, chance.at_most)
    };

    // A quarter of the jobs take up to four times as long.
    assert_eq!(bounds(1, length - READ_STEP), (0.0, 0.0));
    assert_eq!(bounds(1, length * 2), (0.0, 1.0));
    assert_eq!(bounds(1, length * 4), (1.0, 1.0));
    // Four times the jobs may save up to three quarters of the time.
    assert_eq!(bounds(16, length / 4 - READ_STEP), (0.0, 0.0));
    assert_eq!(bounds(16, length / 2), (0.0, 1.0));
    assert_eq!(bounds(16, length), (1.0, 1.0));
}

#[test]
fn the_late_end_is_the_time_for_its_chance_with_room_for_timing() {
    let earlier: Vec<Run> = [10, 30, 14, 40, 18, 50].map(|at| build(at, 40)).into();
    let mut outlook = expected(after(&earlier, &[]));

    outlook.margins.timing = 0.5;

    let by = outlook.finish(1).by(HIGH).unwrap();
    assert_eq!(outlook.end(1).late, Some(by.mul_f64(1.5)));
    assert_eq!(outlook.end(1).likely, outlook.finish(1).by(LIKELY));
}
