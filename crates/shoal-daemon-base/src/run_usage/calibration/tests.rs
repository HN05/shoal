use super::*;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// Whole runs that reached `peaks` GiB, the earliest first.
fn whole(peaks: &[u64]) -> History {
    History::of(
        peaks
            .iter()
            .map(|peak| Observation::Exact(peak * GIB))
            .collect::<Vec<_>>(),
    )
}

/// The memory errors of `history`, as its own.
fn own_errors(history: &History) -> Errors {
    Errors {
        errors: history.errors(Measure::Memory),
        source: EstimateSource::Own,
    }
}

/// The estimate of a run predicted at `central` bytes, with the margin
/// `errors` set.
fn memory_estimate(central: f64, errors: &Errors) -> Option<Estimate> {
    let memory = part(Measure::Memory, central, EstimateSource::Own, errors)?;
    Some(estimate(memory, None))
}

/// The request the stops of these histories ran for.
fn stopped_request() -> ExecutionId {
    "stopped".into()
}

/// A run of [`stopped_request`] cut short at `bytes`, past its estimate.
fn stop(bytes: u64) -> Sample {
    Sample {
        observation: Observation::AtLeast(bytes),
        request: Some(stopped_request()),
    }
}

/// The estimate of `history` from its own runs and errors, for a rerun of
/// `request`, or a new request.
fn estimate_for(history: &History, request: Option<&ExecutionId>) -> Option<Estimate> {
    memory_estimate(history.central(request)?, &own_errors(history))
}

/// The estimate of `history` from its own runs and errors, for a rerun of
/// [`stopped_request`].
fn own_estimate(history: &History) -> Option<Estimate> {
    estimate_for(history, Some(&stopped_request()))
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
    history.0.push(stop(14 * GIB));

    let after = own_estimate(&history).map(|estimate| estimate.memory);

    assert!(
        after > Some(14 * GIB) && after > before,
        "before {before:?}, after {after:?}"
    );
}

#[test]
fn a_stop_sets_the_floor_and_the_errors_the_margin_above_it() {
    let mut history = whole(&[8, 8, 8, 8, 8, 8, 8, 8, 8, 12]);
    history.0.push(stop(12 * GIB));

    // The errors are eight of nothing and two of 4 GiB, of which the 90th
    // percentile is 4 GiB: 12 GiB and 4 GiB more.
    let covered = covered_miss(&history.errors(Measure::Memory));
    assert_eq!(covered, Some((4 * GIB) as f64));
    let raised = own_estimate(&history).map(|estimate| estimate.memory);
    assert_eq!(raised, Some(16 * GIB));
}

#[test]
fn a_lone_stop_on_a_steady_key_adds_only_its_errors_margin() {
    let mut history = whole(&[8; 30]);
    history.0.push(stop(12 * GIB));

    let raised = own_estimate(&history).map(|estimate| estimate.memory);

    assert_eq!(raised, Some(12 * GIB));
}

#[test]
fn a_whole_run_after_a_stop_ends_its_floor_but_not_its_error() {
    let mut history = whole(&[8, 8, 8]);
    history.0.push(stop(16 * GIB));
    history.0.push(Sample::from(Observation::Exact(8 * GIB)));

    assert_eq!(
        history.central(Some(&stopped_request())),
        Some((8 * GIB) as f64)
    );
    let errors = history.errors(Measure::Memory);
    assert_eq!(errors, [0.0, 0.0, (8 * GIB) as f64, 0.0]);
}

#[test]
fn a_stop_below_its_prediction_tells_no_error() {
    let mut history = whole(&[8, 8]);
    history.0.push(stop(4 * GIB));

    assert_eq!(history.errors(Measure::Memory), [0.0]);
    assert_eq!(
        history.central(Some(&stopped_request())),
        Some((8 * GIB) as f64)
    );
}

#[test]
fn a_key_with_only_stopped_runs_predicts_its_highest_peak() {
    let history = History::of(vec![
        Observation::AtLeast(3 * GIB),
        Observation::AtLeast(5 * GIB),
    ]);

    assert_eq!(
        history.central(Some(&stopped_request())),
        Some((5 * GIB) as f64)
    );
    assert_eq!(history.errors(Measure::Memory), Vec::<f64>::new());
}

/// A run that reached 5 bytes, admitted at `estimate`.
fn ran(estimate: Option<u64>, whole: bool, oom_killed: bool) -> Ran {
    Ran {
        peak: 5,
        estimate,
        active: None,
        whole,
        oom_killed,
        jobs: None,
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
fn a_family_s_misses_add_their_bytes_to_a_command_that_predicts_more() {
    // Runs predicted at 2.0 GiB, of which two reached 6 GiB: nine misses of
    // nothing and two of 4 GiB, whose 90th percentile is 4 GiB.
    let mut peaks = vec![2; 10];
    peaks.extend([6, 6]);
    let family = own_errors(&whole(&peaks));
    let central = 16_282 * MIB;

    let estimate = memory_estimate(central as f64, &family);

    assert_eq!(margin(estimate), 4 * GIB);
    assert_eq!(
        estimate.map(|estimate| estimate.memory),
        Some(central + 4 * GIB)
    );
}

#[test]
fn a_whole_run_far_under_its_prediction_raises_no_estimate() {
    let mut history = whole(&[16; 11]);
    history.0.push(Sample::from(Observation::Exact(2 * GIB)));

    let estimate = own_estimate(&history);

    assert_eq!(margin(estimate), 0);
    assert_eq!(estimate.map(|estimate| estimate.memory), Some(16 * GIB));
}

#[test]
fn a_duration_s_margin_is_a_share_of_its_prediction() {
    let history = History::of(
        [60, 60, 90, 60]
            .into_iter()
            .map(Observation::Exact)
            .collect::<Vec<_>>(),
    );
    let errors = Errors {
        errors: history.errors(Measure::Duration),
        source: EstimateSource::Own,
    };
    assert_eq!(errors.errors, [0.0, 0.5, 0.0]);

    let margin_of = |central| {
        part(Measure::Duration, central, EstimateSource::Own, &errors).map(|part| part.margin)
    };

    // The 90th percentile of the shares is 0.4.
    let (short, long) = (margin_of(60.0), margin_of(600.0));
    assert!(
        short.is_some_and(|short| (short - 24.0).abs() < 1e-9),
        "{short:?}"
    );
    assert!(
        long.is_some_and(|long| (long - 240.0).abs() < 1e-9),
        "{long:?}"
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
    let part = part(Measure::Memory, GIB as f64, EstimateSource::Own, &errors);
    assert_eq!(part, None);
}

/// Histories of a few runs, whole or stopped, of up to 32 GiB, each stop
/// a run of [`stopped_request`].
fn histories() -> impl proptest::strategy::Strategy<Value = History> {
    use proptest::prelude::*;
    let run = (any::<bool>(), 0..32 * GIB).prop_map(|(whole, peak)| match whole {
        true => Sample::from(Observation::Exact(peak)),
        false => stop(peak),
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
        proptest::prop_assert!(estimate.memory as f64 >= history.central(Some(&stopped_request())).unwrap_or(0.0).floor());
        let stops = (history.0.iter().rev()).map_while(|run| match run.observation {
            Observation::AtLeast(peak) => Some(peak),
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
        let errors = history.errors(Measure::Memory);
        let Some(covered) = covered_miss(&errors) else {
            return Ok(());
        };
        let past = errors.iter().filter(|error| **error > covered).count();
        proptest::prop_assert!(past <= errors.len().div_ceil(10), "{past} of {errors:?} past {covered}");
    }

    /// A memory margin is a size: the same errors add the same bytes to
    /// any prediction.
    #[test]
    fn a_memory_margin_never_depends_on_its_prediction(
        history in histories(),
        central in 0..64 * GIB,
        other in 0..64 * GIB,
    ) {
        let errors = own_errors(&history);
        let margin_of = |central: u64| {
            part(Measure::Memory, central as f64, EstimateSource::Own, &errors)
                .map(|part| part.margin)
        };
        proptest::prop_assert_eq!(margin_of(central), margin_of(other));
    }

    /// Runs that miss by the same bytes at any size get the same margin.
    #[test]
    fn misses_alike_in_bytes_get_one_margin_at_any_size(
        history in histories(),
        size in 0..32 * GIB,
        other in 0..32 * GIB,
    ) {
        let at = |size: u64| {
            let runs = history.0.iter().map(|run| match run.observation {
                Observation::Exact(peak) => Observation::Exact(peak + size),
                Observation::AtLeast(peak) => Observation::AtLeast(peak + size),
            });
            margin(own_estimate(&History::of(runs)))
        };
        proptest::prop_assert_eq!(at(size), at(other));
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
        let ran = Ran { peak, estimate: admitted, active: None, whole: oom_killed, oom_killed, jobs: None };
        let observed = Measure::Memory.observe(ran);
        proptest::prop_assert_eq!(observed, Some(Observation::AtLeast(peak)));
        history.0.extend(observed.map(|observation| Sample {
            observation,
            request: Some(stopped_request()),
        }));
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

    let history = History::latest(runs.into_iter().map(Sample::from).collect());

    assert_eq!(history.0.len(), OBSERVED_RUNS);
    let errors = history.errors(Measure::Memory);
    assert!(errors.iter().all(|error| *error == 0.0), "{errors:?}");
}

#[test]
fn another_request_s_stop_raises_an_estimate_only_by_its_error() {
    let mut history = whole(&[8; 30]);
    history.0.push(stop(186 * GIB));

    let rerun = own_estimate(&history).map(|estimate| estimate.memory);
    let other = estimate_for(&history, None).map(|estimate| estimate.memory);
    let another: ExecutionId = "another".into();
    let another = estimate_for(&history, Some(&another)).map(|estimate| estimate.memory);

    assert_eq!(
        rerun,
        Some(186 * GIB),
        "its own rerun needs at least its peak"
    );
    assert_eq!(other, Some(8 * GIB), "one miss in 30 is past the margin");
    assert_eq!(another, other);
}

#[test]
fn a_key_learns_an_underestimate_from_enough_requests_stopped_past_it() {
    let mut history = whole(&[8; 20]);
    let estimates: Vec<Option<u64>> = (0..4)
        .map(|request| {
            history.0.push(Sample {
                observation: Observation::AtLeast(10 * GIB),
                request: Some(format!("request {request}").into()),
            });
            estimate_for(&history, None).map(|estimate| estimate.memory)
        })
        .collect();

    // Each request stopped at 10 against an estimate of 8 missed by at
    // least 2, so four of 23 errors carry the margin to 2.
    assert_eq!(estimates[0], Some(8 * GIB));
    assert!(estimates[2] > estimates[0], "{estimates:?}");
    assert_eq!(estimates[3], Some(10 * GIB));
}

#[test]
fn a_quantile_reads_its_largest_value_until_there_are_enough() {
    for (share, enough) in [(COVERED, 11), (0.95, 21)] {
        assert_eq!(enough_errors(share), enough, "at {share}");
        let with_one_far = |count: usize| {
            let mut values = vec![0.0; count - 1];
            values.push(100.0);
            quantile(values, share)
        };
        assert!(with_one_far(enough - 1) > 0.0, "one below, at {share}");
        assert_eq!(with_one_far(enough), 0.0, "at it, at {share}");
        assert_eq!(with_one_far(enough + 1), 0.0, "one above, at {share}");
    }
}

#[test]
fn a_stop_of_an_unknown_request_raises_every_run() {
    let mut history = whole(&[8; 30]);
    history.0.push(Sample::from(Observation::AtLeast(12 * GIB)));

    let raised = estimate_for(&history, None).map(|estimate| estimate.memory);

    assert_eq!(raised, Some(12 * GIB));
}
