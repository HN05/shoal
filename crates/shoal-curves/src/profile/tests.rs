use super::*;

const SECOND: Duration = Duration::from_secs(1);

fn span(from: u32, to: u32, bytes: u64) -> (Range<Duration>, u64) {
    (SECOND * from..SECOND * to, bytes)
}

#[test]
fn each_step_holds_the_most_of_the_spans_it_overlaps() {
    let profile = Profile::of_spans([span(0, 5, 3), span(5, 10, 7), span(10, 30, 2)], 0);
    assert_eq!(profile, Profile::new(vec![7, 2, 2], 0));
}

#[test]
fn a_step_no_span_overlaps_holds_nothing() {
    let profile = Profile::of_spans([span(0, 10, 4), span(20, 30, 6)], 1);
    assert_eq!(profile, Profile::new(vec![4, 0, 6], 1));
}

#[test]
fn steps_past_the_horizon_raise_what_the_profile_holds_after_it() {
    let mut steps = vec![1; PROFILE_STEPS];
    steps.push(9);
    steps.push(3);
    let profile = Profile::new(steps, 2);
    assert_eq!(profile.len(), PROFILE_STEPS);
    assert_eq!(profile.at(PROFILE_STEPS), 9);
    let horizon = u32::try_from(PROFILE_STEP.as_secs()).unwrap() * PROFILE_STEPS as u32;
    let spanned = Profile::of_spans([span(horizon, horizon + 10, 9)], 2);
    assert_eq!((spanned.len(), spanned.at(PROFILE_STEPS)), (0, 9));
}

#[test]
fn a_run_holds_at_least_what_it_holds_now_in_its_first_step() {
    let flat = Profile::flat(4).holding_now(6);
    assert_eq!((flat.at(0), flat.at(1)), (6, 4));
    let falling = Profile::new(vec![8, 2], 0).holding_now(5);
    assert_eq!(falling, Profile::new(vec![8, 2], 0));
}

#[test]
fn two_profiles_add_up_in_each_step() {
    let sum = Profile::new(vec![1, 2], 3).plus(&Profile::new(vec![10], 20));
    assert_eq!(sum, Profile::new(vec![11, 22], 23));
}

#[test]
fn profiles_that_hold_the_same_in_every_step_are_equal() {
    assert_eq!(Profile::new(vec![3, 5, 5], 5), Profile::new(vec![3], 5));
    assert_eq!(Profile::new(vec![2, 2], 2), Profile::flat(2));
}

#[test]
fn a_deferred_profile_holds_what_it_holds_now_until_its_demand_comes_later() {
    let profile = Profile::new(vec![4, 9], 6);
    let deferred = profile.deferred(PROFILE_STEP * 2 + PROFILE_STEP / 2, 1);
    assert_eq!(deferred, Profile::new(vec![1, 1, 4, 9], 6));
    assert_eq!(profile.deferred(std::time::Duration::ZERO, 1), profile);
    // A wait past the steps a profile tells apart leaves it what it holds
    // after them.
    let long = Profile::flat(5).deferred(PROFILE_STEP * (PROFILE_STEPS as u32 + 1), 1);
    assert_eq!((long.at(PROFILE_STEPS - 1), long.at(PROFILE_STEPS)), (1, 5));
}
