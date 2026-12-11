use super::*;

const GIB: u64 = 1 << 30;

/// Whole runs that reached `peaks` GiB, the earliest first.
fn whole(peaks: &[u64]) -> History {
    History(
        peaks
            .iter()
            .map(|peak| Observation::Exact(peak * GIB))
            .collect(),
    )
}

/// The estimate of `history` from its own runs and errors.
fn own_estimate(history: &History) -> Option<Estimate> {
    let errors = Errors {
        errors: history.errors(),
        source: EstimateSource::Own,
    };
    let memory = part(history.central()?, EstimateSource::Own, &errors)?;
    Some(estimate(memory, None))
}

fn margin(estimate: Option<Estimate>) -> u64 {
    (estimate.and_then(|estimate| estimate.margin)).map_or(0, |margin| margin.memory)
}

#[test]
fn a_steady_key_gets_a_smaller_margin_than_a_noisy_one() {
    let steady = whole(&[10, 10, 11, 10, 10, 11, 10, 10, 11, 10, 10, 11]);
    let noisy = whole(&[10, 2, 18, 9, 1, 20, 10, 3, 17, 11, 0, 19]);

    let (steady, noisy) = (own_estimate(&steady), own_estimate(&noisy));

    assert!(
        margin(steady) < margin(noisy),
        "steady {steady:?}, noisy {noisy:?}"
    );
    assert!(margin(steady) <= 2 * GIB, "steady {steady:?}");
}

#[test]
fn a_stop_raises_the_estimate_above_the_stopped_peak() {
    let mut history = whole(&[8, 9, 8, 9, 8, 9, 8, 9, 8, 9, 8, 9]);
    let before = own_estimate(&history).map(|estimate| estimate.memory);
    history.0.push(Observation::AtLeast(14 * GIB));

    let after = own_estimate(&history).map(|estimate| estimate.memory);

    assert!(
        after > Some(14 * GIB) && after > before,
        "before {before:?}, after {after:?}"
    );
}

#[test]
fn a_stop_sets_the_floor_and_the_errors_the_margin_above_it() {
    let mut history = whole(&[8, 8, 8, 8, 8, 8, 8, 8, 8, 12]);
    history.0.push(Observation::AtLeast(12 * GIB));

    // The errors are eight of nothing and two of half the prediction, of
    // which the 90th percentile is 0.5: 12 GiB and half again.
    assert_eq!(margin_share(&history.errors()), Some(0.5));
    let raised = own_estimate(&history).map(|estimate| estimate.memory);
    assert_eq!(raised, Some(18 * GIB));
}

#[test]
fn a_lone_stop_on_a_steady_key_adds_only_its_errors_margin() {
    let mut history = whole(&[8; 30]);
    history.0.push(Observation::AtLeast(12 * GIB));

    let raised = own_estimate(&history).map(|estimate| estimate.memory);

    assert_eq!(raised, Some(12 * GIB));
}

#[test]
fn a_whole_run_after_a_stop_ends_its_floor_but_not_its_error() {
    let mut history = whole(&[8, 8, 8]);
    history.0.push(Observation::AtLeast(16 * GIB));
    history.0.push(Observation::Exact(8 * GIB));

    assert_eq!(history.central(), Some((8 * GIB) as f64));
    assert_eq!(history.errors(), [0.0, 0.0, 1.0, 0.0]);
}

#[test]
fn a_stop_below_its_prediction_tells_no_error() {
    let mut history = whole(&[8, 8]);
    history.0.push(Observation::AtLeast(4 * GIB));

    assert_eq!(history.errors(), [0.0]);
    assert_eq!(history.central(), Some((8 * GIB) as f64));
}

#[test]
fn a_key_with_only_stopped_runs_predicts_its_highest_peak() {
    let history = History(vec![
        Observation::AtLeast(3 * GIB),
        Observation::AtLeast(5 * GIB),
    ]);

    assert_eq!(history.central(), Some((5 * GIB) as f64));
    assert_eq!(history.errors(), Vec::<f64>::new());
}

/// A run that reached 5 bytes, admitted at `estimate`.
fn ran(estimate: Option<u64>, whole: bool, oom_killed: bool) -> Ran {
    Ran {
        peak: 5,
        estimate,
        active: None,
        whole,
        oom_killed,
    }
}

#[test]
fn a_whole_run_tells_what_it_reached_within_its_estimate_or_past_it() {
    for estimate in [Some(5), Some(4), None] {
        assert_eq!(
            Observation::of(&ran(estimate, true, false)),
            Some(Observation::Exact(5))
        );
    }
}

#[test]
fn a_run_cut_short_or_oom_killed_past_its_estimate_needed_more() {
    for (whole, oom_killed) in [(false, false), (false, true), (true, true)] {
        assert_eq!(
            Observation::of(&ran(Some(4), whole, oom_killed)),
            Some(Observation::AtLeast(5))
        );
    }
}

#[test]
fn a_stop_within_the_estimate_tells_nothing_and_one_without_an_estimate_overran() {
    assert_eq!(Observation::of(&ran(Some(5), false, false)), None);
    assert_eq!(Observation::of(&ran(Some(8), false, true)), None);
    assert_eq!(
        Observation::of(&ran(None, false, false)),
        Some(Observation::AtLeast(5))
    );
}

#[test]
fn a_run_tells_how_long_its_key_takes_only_when_whole() {
    assert_eq!(
        Observation::of_duration(60, true, false),
        Some(Observation::Exact(60))
    );
    assert_eq!(Observation::of_duration(60, false, false), None);
    assert_eq!(Observation::of_duration(60, true, true), None);
}

#[test]
fn a_duration_rounds_up_to_whole_seconds_with_its_margin() {
    let memory = Part {
        central: GIB as f64,
        source: EstimateSource::Own,
        margin: 0.0,
        errors: EstimateSource::Own,
    };
    let duration = Part {
        central: 59.2,
        source: EstimateSource::Family,
        margin: 5.5,
        errors: EstimateSource::Repository,
    };

    let estimate = estimate(memory, Some(duration));

    let expected = ExpectedDuration {
        seconds: 66,
        margin: 6,
        source: EstimateSource::Family,
        errors: EstimateSource::Repository,
    };
    assert_eq!(estimate.duration, Some(expected));
}

#[test]
fn a_key_without_errors_is_unknown() {
    let errors = Errors {
        errors: Vec::new(),
        source: EstimateSource::Repository,
    };
    assert_eq!(part(GIB as f64, EstimateSource::Own, &errors), None);
}

/// Histories of a few runs, whole or stopped, of up to 32 GiB.
fn histories() -> impl proptest::strategy::Strategy<Value = History> {
    use proptest::prelude::*;
    let run = (any::<bool>(), 0..32 * GIB).prop_map(|(whole, peak)| match whole {
        true => Observation::Exact(peak),
        false => Observation::AtLeast(peak),
    });
    proptest::collection::vec(run, 0..60).prop_map(History)
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// An estimate never falls below its central prediction, and a run
    /// protection stopped since the latest whole one never reaches past it.
    #[test]
    fn an_estimate_covers_its_central_prediction_and_every_later_stop(history in histories()) {
        let Some(estimate) = own_estimate(&history) else {
            return Ok(());
        };
        proptest::prop_assert!(estimate.memory as f64 >= history.central().unwrap_or(0.0).floor());
        let stops = (history.0.iter().rev()).map_while(|run| match run {
            Observation::AtLeast(peak) => Some(*peak),
            Observation::Exact(_) => None,
        });
        for peak in stops {
            proptest::prop_assert!(estimate.memory >= peak, "{estimate:?} below {peak}");
        }
    }

    /// The margin covers the share of errors it targets: no more than one
    /// error in ten, rounded up, lies past it.
    #[test]
    fn a_margin_leaves_about_one_error_in_ten_past_it(history in histories()) {
        let errors = history.errors();
        let Some(share) = margin_share(&errors) else {
            return Ok(());
        };
        let past = errors.iter().filter(|error| **error > share).count();
        proptest::prop_assert!(past <= errors.len().div_ceil(10), "{past} of {errors:?} past {share}");
    }

    /// A run past the estimate it was admitted at, however it ended
    /// short, never leaves the next estimate below its peak.
    #[test]
    fn a_run_past_its_estimate_never_leaves_the_next_below_its_peak(
        mut history in histories(),
        over in 1..16 * GIB,
        oom_killed in proptest::bool::ANY,
    ) {
        let admitted = own_estimate(&history).map(|estimate| estimate.memory);
        let peak = admitted.unwrap_or(0) + over;
        let ran = Ran { peak, estimate: admitted, active: None, whole: oom_killed, oom_killed };
        let observed = Measure::Memory.observe(ran);
        proptest::prop_assert_eq!(observed, Some(Observation::AtLeast(peak)));
        history.0.extend(observed);
        let Some(next) = own_estimate(&history) else {
            return Ok(());
        };
        proptest::prop_assert!(next.memory >= peak, "{next:?} below {peak}");
    }
}

#[test]
fn errors_read_only_the_latest_observed_runs() {
    let mut runs: Vec<Observation> = (0..20)
        .map(|n| Observation::Exact(if n % 2 == 0 { GIB } else { 30 * GIB }))
        .collect();
    runs.extend(std::iter::repeat_n(
        Observation::Exact(8 * GIB),
        OBSERVED_RUNS,
    ));

    let history = History::latest(runs);

    assert_eq!(history.0.len(), OBSERVED_RUNS);
    assert!(
        history.errors().iter().all(|error| *error == 0.0),
        "{:?}",
        history.errors()
    );
}
