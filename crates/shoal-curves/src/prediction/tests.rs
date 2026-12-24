use proptest::prelude::*;

use super::shortfall::ENOUGH_SHORTFALLS;
use super::*;
use crate::{Programs, Reading, Recording};

const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;

/// A curve in steps of 5 seconds that holds `memory` bytes in each step,
/// run at `concurrency`.
fn curve(memory: &[u64], concurrency: Option<u32>) -> Curve {
    let step = |memory: &u64| {
        Some(Step {
            memory: *memory,
            millicores: None,
            concurrency,
            programs: Programs::new(),
            fifo: crate::FifoUse::Unknown,
        })
    };
    Curve::new(5, memory.iter().map(step).collect())
}

/// The first `steps` of `curve`, with one more, still filling, after them.
fn so_far(memory: &[u64], steps: usize, concurrency: Option<u32>) -> Curve {
    let mut started = memory[..steps].to_vec();
    started.push(memory[steps.min(memory.len() - 1)]);
    curve(&started, concurrency)
}

fn matcher(earlier: &[Curve]) -> Matcher {
    Matcher::new(earlier, []).expect("enough earlier runs")
}

/// A build that peaks while it compiles, then runs its tests small.
const BUILD: [u64; 12] = [
    GIB,
    2 * GIB,
    6 * GIB,
    8 * GIB,
    8 * GIB,
    6 * GIB,
    GIB,
    GIB,
    GIB,
    GIB,
    GIB,
    GIB,
];

#[test]
fn a_run_past_the_peak_of_matching_runs_is_predicted_their_small_rest() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    matcher.follow(&so_far(&BUILD, 3, None));
    let rising = matcher.prediction().unwrap();
    assert_eq!(rising.per_unit, 8 * GIB);
    matcher.follow(&so_far(&BUILD, 9, None));
    let tail = matcher.prediction().unwrap();
    assert_eq!(
        tail,
        Prediction {
            per_unit: GIB,
            neighbours: 3,
            missed_by: None,
        }
    );
}

#[test]
fn a_run_that_starts_as_the_small_runs_did_is_predicted_their_need() {
    let cold = [2 * GIB, 3 * GIB, 6 * GIB, 8 * GIB, 8 * GIB, 2 * GIB];
    let warm = [200 * MIB, 300 * MIB, 500 * MIB, 300 * MIB];
    let earlier = [
        curve(&cold, None),
        curve(&cold, None),
        curve(&warm, None),
        curve(&warm, None),
        curve(&warm, None),
    ];
    let mut matcher = matcher(&earlier);
    matcher.follow(&so_far(&warm, 3, None));
    let prediction = matcher.prediction().unwrap();
    assert_eq!(
        prediction,
        Prediction {
            per_unit: 500 * MIB,
            neighbours: 3,
            missed_by: None,
        }
    );
}

#[test]
fn runs_at_other_concurrency_match_by_their_cost_per_unit() {
    let wide: Vec<u64> = BUILD.iter().map(|memory| memory * 8).collect();
    let earlier = vec![curve(&wide, Some(8)); 3];
    let mut matcher = matcher(&earlier);
    let narrow: Vec<u64> = BUILD.iter().map(|memory| memory * 2).collect();
    matcher.follow(&so_far(&narrow, 9, Some(2)));
    let prediction = matcher.prediction().unwrap();
    assert_eq!(prediction.per_unit, GIB);
    assert_eq!(prediction.memory(2, 100), 2 * GIB + 100);
}

#[test]
fn a_key_with_too_few_runs_with_curves_predicts_nothing() {
    let earlier = [curve(&BUILD, None), curve(&BUILD, None), curve(&[], None)];
    assert!(Matcher::new(&earlier, []).is_none());
}

#[test]
fn a_run_too_young_to_match_is_predicted_nothing() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    matcher.follow(&so_far(&BUILD, MIN_MATCHED_STEPS - 1, None));
    assert_eq!(matcher.prediction(), None);
}

#[test]
fn a_run_unlike_every_earlier_run_is_predicted_nothing() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    let larger: Vec<u64> = BUILD.iter().map(|memory| memory * 4).collect();
    matcher.follow(&so_far(&larger, 6, None));
    assert_eq!(matcher.prediction(), None);
}

#[test]
fn a_run_past_the_end_of_every_neighbour_is_predicted_nothing() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    let mut longer = BUILD.to_vec();
    longer.extend([GIB; 4]);
    matcher.follow(&so_far(&longer, BUILD.len(), None));
    assert!(matcher.prediction().is_some());
    matcher.follow(&so_far(&longer, BUILD.len() + 2, None));
    assert_eq!(matcher.prediction(), None);
}

#[test]
fn a_doubled_step_starts_the_matching_over() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    matcher.follow(&so_far(&BUILD, 9, None));
    let doubled = Curve::new(10, so_far(&BUILD, 3, None).steps().to_vec());
    matcher.follow(&doubled);
    assert_eq!(matcher.prediction().unwrap().per_unit, 8 * GIB);
}

#[test]
fn a_run_that_peaks_again_past_its_prediction_falls_short_by_the_excess() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    let mut late_peak = BUILD.to_vec();
    late_peak[10] = 3 * GIB;
    matcher.follow(&so_far(&BUILD, 10, None));
    assert_eq!(matcher.shortfall(), Some(0));
    matcher.follow(&so_far(&late_peak, 11, None));
    assert_eq!(matcher.shortfall(), Some(2 * GIB));
}

#[test]
fn a_run_that_peaks_in_its_last_step_falls_short_by_the_excess() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    let mut late_peak = BUILD.to_vec();
    late_peak[10] = 3 * GIB;
    matcher.follow(&so_far(&late_peak, 10, None));
    assert_eq!(matcher.shortfall(), Some(2 * GIB));
}

#[test]
fn a_run_short_at_higher_concurrency_falls_short_by_each_unit_excess() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    let mut late_peak: Vec<u64> = BUILD.iter().map(|memory| memory * 4).collect();
    late_peak[10] = 6 * GIB;
    matcher.follow(&so_far(&late_peak, 11, Some(4)));
    assert_eq!(matcher.shortfall(), Some(2 * GIB));
}

#[test]
fn a_run_never_predicted_has_no_shortfall() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    matcher.follow(&so_far(&BUILD, MIN_MATCHED_STEPS - 1, None));
    assert_eq!(matcher.shortfall(), None);
}

#[test]
fn a_doubled_step_compares_no_step_before_its_prediction_again() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    matcher.follow(&so_far(&BUILD, 9, None));
    let doubled = Curve::new(
        10,
        curve(&[2 * GIB, 8 * GIB, 8 * GIB, GIB, GIB], None)
            .steps()
            .to_vec(),
    );
    matcher.follow(&doubled);
    assert_eq!(matcher.shortfall(), Some(0));
}

#[test]
fn a_doubled_step_compares_the_part_no_step_compared_before() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    matcher.follow(&so_far(&BUILD, 9, None));
    let doubled = Curve::new(
        10,
        curve(&[2 * GIB, 8 * GIB, 8 * GIB, GIB, 3 * GIB, GIB], None)
            .steps()
            .to_vec(),
    );
    matcher.follow(&doubled);
    assert_eq!(matcher.shortfall(), Some(2 * GIB));
}

#[test]
fn a_final_curve_that_starts_late_is_compared_where_its_steps_fell() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    matcher.follow(&so_far(&BUILD, 10, None));
    let mut late_peak = BUILD.to_vec();
    late_peak[9] = 3 * GIB;
    matcher.end(&curve(&late_peak[..10], None), Duration::from_secs(5));
    assert_eq!(matcher.shortfall(), Some(2 * GIB));
}

#[test]
fn a_final_curve_whose_sampling_began_late_is_compared_where_its_steps_fell() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut forecast = Forecast::new(&earlier, []).unwrap();
    for (step, memory) in BUILD.iter().enumerate().take(11) {
        forecast.record(Reading {
            at: Duration::from_secs(5) * u32::try_from(step).unwrap(),
            memory: *memory,
            cpu: None,
            concurrency: None,
            programs: Programs::new(),
            fifo: crate::FifoUse::Unknown,
        });
    }
    assert_eq!(forecast.shortfall(), Some(0));
    // Its sampling began 7 seconds after the readings, however long the
    // run took to start.
    let mut late_peak = BUILD.to_vec();
    late_peak[9] = 3 * GIB;
    forecast.end(&curve(&late_peak[..10], None), Duration::from_secs(55));
    assert_eq!(forecast.shortfall(), Some(2 * GIB));
}

/// A reading of `memory` made `at` seconds after the clock it is given by.
fn reading(at: u64, memory: u64) -> Reading {
    Reading {
        at: Duration::from_secs(at),
        memory,
        cpu: None,
        concurrency: None,
        programs: Programs::new(),
        fifo: crate::FifoUse::Unknown,
    }
}

#[test]
fn a_forecast_that_joins_a_run_predicts_it_as_one_that_followed_it_from_its_start() {
    let earlier = vec![curve(&BUILD, None); 3];
    let readings = BUILD.iter().enumerate().take(11);
    let times = readings.map(|(step, memory)| (5 * step as u64, *memory));
    let (before, after): (Vec<_>, Vec<_>) = times.partition(|(at, _)| *at < 30);
    let mut followed = Forecast::new(&earlier, []).unwrap();
    let mut so_far = Recording::new(crate::READ_STEP);
    for (at, memory) in &before {
        followed.record(reading(*at, *memory));
        so_far.record(reading(*at, *memory));
    }
    let mut joined = Forecast::new(&earlier, []).unwrap().joined(so_far);
    assert_eq!(joined.prediction(), followed.prediction());
    // It joined at the latest reading, 25 seconds into the run.
    for (at, memory) in &after {
        followed.record(reading(*at, *memory));
        joined.record(reading(at - 25, *memory));
    }
    assert_eq!(joined.prediction(), followed.prediction());
    assert_eq!(joined.prediction().unwrap().per_unit, GIB);
    let mut late_peak = BUILD.to_vec();
    late_peak[9] = 3 * GIB;
    followed.end(&curve(&late_peak[..10], None), Duration::from_secs(50));
    joined.end(&curve(&late_peak[..10], None), Duration::from_secs(25));
    assert_eq!(joined.shortfall(), Some(2 * GIB));
    assert_eq!(joined.shortfall(), followed.shortfall());
}

#[test]
fn a_prediction_adds_the_largest_shortfall_of_enough_predicted_runs() {
    let earlier = vec![curve(&BUILD, None); 3];
    let shortfalls = (1..=ENOUGH_SHORTFALLS as u64).map(|run| run * MIB);
    let mut matcher = Matcher::new(&earlier, shortfalls).unwrap();
    matcher.follow(&so_far(&BUILD, 9, None));
    let prediction = matcher.prediction().unwrap();
    assert_eq!(prediction.missed_by, Some(ENOUGH_SHORTFALLS as u64 * MIB));
    assert_eq!(prediction.memory(2, GIB), 2 * GIB + 10 * MIB);
}

#[test]
fn a_prediction_from_too_few_predicted_runs_adds_its_estimate_margin() {
    let earlier = vec![curve(&BUILD, None); 3];
    let shortfalls = vec![MIB; ENOUGH_SHORTFALLS - 1];
    let mut matcher = Matcher::new(&earlier, shortfalls).unwrap();
    matcher.follow(&so_far(&BUILD, 9, None));
    let prediction = matcher.prediction().unwrap();
    assert_eq!(prediction.memory(1, 3 * GIB), GIB + 3 * GIB);
}

#[test]
fn a_run_rising_to_its_peak_is_predicted_the_peak_then_the_small_rest_over_time() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    matcher.follow(&so_far(&BUILD, 3, None));
    let rest = matcher.rest().unwrap().memory(1, 0);
    assert_eq!(rest.at(0), 8 * GIB, "{rest:?}");
    assert_eq!(rest.highest(), 8 * GIB, "{rest:?}");
    assert_eq!(rest.at(rest.len() - 1), GIB, "{rest:?}");
    assert_eq!(rest.at(rest.len()), 0, "{rest:?}");
}

#[test]
fn a_rest_counts_each_unit_and_the_margin_until_the_neighbours_end() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    matcher.follow(&so_far(&BUILD, 9, None));
    let rest = matcher.rest().unwrap().memory(4, 100);
    assert_eq!(rest.at(0), 4 * GIB + 100, "{rest:?}");
    assert_eq!(rest.at(rest.len()), 0, "{rest:?}");
}

#[test]
fn a_matcher_that_predicts_nothing_predicts_no_rest() {
    let earlier = vec![curve(&BUILD, None); 3];
    let mut matcher = matcher(&earlier);
    matcher.follow(&so_far(&BUILD, MIN_MATCHED_STEPS - 1, None));
    assert_eq!(matcher.rest(), None);
}

#[test]
fn a_waiting_run_is_counted_at_what_all_but_the_rarest_runs_held_in_each_step() {
    let mut earlier = vec![curve(&BUILD, None); 19];
    let cold: Vec<u64> = BUILD.iter().map(|memory| memory * 3).collect();
    earlier.push(curve(&cold, None));
    let profile = waiting_profile(&earlier).unwrap();
    assert_eq!(profile.highest(), 8 * GIB, "{profile:?}");
    earlier.push(curve(&cold, None));
    let profile = waiting_profile(&earlier).unwrap();
    assert_eq!(profile.highest(), 24 * GIB, "{profile:?}");
}

#[test]
fn a_waiting_run_holds_nothing_once_nearly_every_run_ended() {
    let short = [4 * GIB; 4];
    let mut earlier = vec![curve(&short, None); 19];
    earlier.push(curve(&BUILD, None));
    let profile = waiting_profile(&earlier).unwrap();
    // Four steps of five seconds fill the first two steps of ten.
    assert_eq!(profile, Profile::new(vec![4 * GIB, 4 * GIB], 0));
}

#[test]
fn a_key_with_too_few_runs_with_curves_has_no_waiting_profile() {
    let earlier = [curve(&BUILD, None), curve(&BUILD, None), curve(&[], None)];
    assert_eq!(waiting_profile(&earlier), None);
}

/// A curve of `steps` steps of 64 MiB to 16 GiB.
fn memories() -> impl Strategy<Value = Vec<u64>> {
    prop::collection::vec(64 * MIB..16 * GIB, MIN_MATCHED_STEPS + 1..60)
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn against_identical_runs_the_prediction_covers_their_rest(
        memory in memories(),
        cut in 0.0..1.0f64,
    ) {
        let earlier = vec![curve(&memory, None); MIN_EARLIER_RUNS];
        let mut matcher = matcher(&earlier);
        let span = memory.len() - MIN_MATCHED_STEPS;
        let steps = MIN_MATCHED_STEPS + (cut * span as f64) as usize;
        matcher.follow(&so_far(&memory, steps, None));
        let prediction = matcher.prediction().unwrap();
        let rest = memory[steps - 1..].iter().max().unwrap();
        let whole = memory.iter().max().unwrap();
        prop_assert!(prediction.per_unit >= *rest, "{prediction:?} below {rest}");
        prop_assert!(prediction.per_unit <= *whole, "{prediction:?} above {whole}");
        let over_time = matcher.rest().unwrap().memory(1, 0);
        prop_assert_eq!(over_time.highest(), prediction.per_unit, "{:?}", over_time);
    }

    #[test]
    fn a_waiting_run_is_counted_within_what_its_runs_held(
        runs in prop::collection::vec(memories(), MIN_EARLIER_RUNS..12),
    ) {
        let earlier: Vec<Curve> = runs.iter().map(|memory| curve(memory, None)).collect();
        let profile = waiting_profile(&earlier).unwrap();
        let highest = runs.iter().flatten().max().unwrap();
        let least_peak = runs.iter().map(|memory| memory.iter().max().unwrap()).min().unwrap();
        prop_assert!(profile.highest() <= *highest, "{profile:?} above {highest}");
        prop_assert!(profile.highest() >= *least_peak, "{profile:?} below {least_peak}");
    }

    #[test]
    fn a_run_far_from_every_earlier_run_falls_back(
        memory in memories(),
        steps in MIN_MATCHED_STEPS..MIN_MATCHED_STEPS + 20,
    ) {
        let earlier = vec![curve(&memory, None); MIN_EARLIER_RUNS];
        let mut matcher = matcher(&earlier);
        let far: Vec<u64> = memory.iter().map(|memory| memory * 64).collect();
        matcher.follow(&so_far(&far, steps.min(far.len() - 1), None));
        prop_assert_eq!(matcher.prediction(), None);
    }
}
