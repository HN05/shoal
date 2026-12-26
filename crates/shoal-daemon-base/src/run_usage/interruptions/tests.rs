use super::*;
use crate::time::UnixTime;
use shoal_curves::Curve;

/// A whole run that took `seconds` and succeeded.
fn ran(seconds: u64) -> StoredRun {
    StoredRun {
        ended_at: UnixTime::from_seconds(1),
        peak_memory: 1 << 30,
        duration: Some(seconds),
        whole: true,
        oom_killed: false,
        estimate: None,
        pauses: Vec::new(),
        stop: None,
        curve: Curve::default(),
        after_stop: false,
        failed: false,
        shortfall: None,
        request: None,
        lesson: None,
        arguments: None,
    }
}

fn after_stop(seconds: u64) -> StoredRun {
    StoredRun {
        after_stop: true,
        ..ran(seconds)
    }
}

fn failed(run: StoredRun) -> StoredRun {
    StoredRun {
        failed: true,
        ..run
    }
}

fn paused(run: StoredRun) -> StoredRun {
    paused_for(30, run)
}

fn paused_for(seconds: u64, run: StoredRun) -> StoredRun {
    StoredRun {
        pauses: vec![seconds],
        ..run
    }
}

const TEN_MINUTES: Duration = Duration::from_secs(600);

#[test]
fn a_stop_keeps_the_share_of_a_whole_run_its_reruns_no_longer_take() {
    let runs = [ran(600), ran(600), ran(600)]
        .into_iter()
        .chain([after_stop(150), after_stop(150), after_stop(150)])
        .collect::<Vec<_>>();

    assert_eq!(of_runs(&runs).kept_by_stop, Some(0.75));
}

#[test]
fn a_stop_keeps_nothing_known_before_enough_runs_after_a_stop() {
    let runs = [
        ran(600),
        ran(600),
        ran(600),
        after_stop(150),
        after_stop(150),
    ];

    assert_eq!(of_runs(&runs).kept_by_stop, None);
}

#[test]
fn failed_runs_tell_nothing_of_what_a_stop_keeps() {
    let failing = || failed(after_stop(10));
    let runs = [ran(600), ran(600), ran(600)]
        .into_iter()
        .chain([after_stop(600), failing(), failing(), failing()])
        .collect::<Vec<_>>();

    assert_eq!(of_runs(&runs).kept_by_stop, None);
}

#[test]
fn a_pause_counts_paused_failures_beyond_the_others_rate_and_chance() {
    let runs = [
        paused(failed(ran(60))),
        paused(failed(ran(60))),
        paused(failed(ran(60))),
        paused(ran(60)),
        ran(60),
        ran(60),
    ];

    assert_eq!(of_runs(&runs).failed_by_pause, Some(2.0));
}

#[test]
fn chance_explains_more_failures_among_more_paused_runs() {
    let paused_runs = (0..20).map(|run| match run {
        0..8 => paused(failed(ran(60))),
        _ => paused(ran(60)),
    });
    let unpaused_runs = (0..10).map(|run| match run {
        0..3 => failed(ran(60)),
        _ => ran(60),
    });
    let runs: Vec<StoredRun> = paused_runs.chain(unpaused_runs).collect();

    let interruptions = of_runs(&runs);

    assert_eq!(interruptions.failed_by_pause, Some(0.0));
    assert_eq!(interruptions.pause_limit(TEN_MINUTES), Some(TEN_MINUTES));
}

#[test]
fn a_pause_risks_nothing_known_before_enough_paused_runs() {
    let runs = [paused(failed(ran(60))), paused(failed(ran(60))), ran(60)];

    assert_eq!(of_runs(&runs).failed_by_pause, None);
}

#[test]
fn runs_survive_the_longest_pause_one_survived_once_a_longer_one_failed() {
    let runs = [
        paused_for(120, ran(600)),
        paused_for(60, ran(600)),
        paused_for(300, failed(ran(600))),
        ran(600),
        ran(600),
        failed(ran(600)),
    ];

    let interruptions = of_runs(&runs);

    assert_eq!(interruptions.survived_pause, Some(Duration::from_secs(120)));
    assert_eq!(
        interruptions.pause_limit(TEN_MINUTES),
        Some(Duration::from_secs(120))
    );
}

#[test]
fn runs_pause_up_to_the_fixed_limit_while_no_failure_follows_a_longer_pause() {
    let runs = [
        paused_for(120, ran(600)),
        paused_for(60, ran(600)),
        paused_for(30, failed(ran(600))),
        ran(600),
        ran(600),
        failed(ran(600)),
    ];

    let interruptions = of_runs(&runs);

    assert_eq!(interruptions.survived_pause, None);
    assert_eq!(interruptions.pause_limit(TEN_MINUTES), Some(TEN_MINUTES));
}

#[test]
fn runs_that_fail_more_often_after_a_pause_never_pause() {
    let runs = [
        paused(failed(ran(60))),
        paused(failed(ran(60))),
        paused(ran(60)),
        ran(60),
    ];

    assert_eq!(of_runs(&runs).pause_limit(TEN_MINUTES), None);
}

#[test]
fn one_failure_after_a_pause_still_lets_runs_pause() {
    let runs = [
        paused(failed(ran(60))),
        paused(ran(60)),
        paused(ran(60)),
        ran(60),
    ];

    let interruptions = of_runs(&runs);

    assert_eq!(interruptions.failed_by_pause, Some(0.0));
    assert_eq!(interruptions.pause_limit(TEN_MINUTES), Some(TEN_MINUTES));
}

#[test]
fn runs_that_survived_no_pause_never_pause() {
    let runs = [
        paused(failed(ran(60))),
        paused(failed(ran(60))),
        paused(failed(ran(60))),
        failed(ran(60)),
    ];

    let interruptions = of_runs(&runs);

    assert_eq!(interruptions.failed_by_pause, Some(0.0));
    assert_eq!(interruptions.pause_limit(TEN_MINUTES), None);
}

/// Whole runs, each paused for up to ten minutes or not, failed or not.
fn key_runs() -> impl proptest::strategy::Strategy<Value = Vec<StoredRun>> {
    use proptest::prelude::*;
    let run = (proptest::option::of(0u64..900), proptest::bool::ANY).prop_map(|(pause, fails)| {
        let run = match pause {
            Some(seconds) => paused_for(seconds, ran(1200)),
            None => ran(1200),
        };
        StoredRun {
            failed: fails,
            ..run
        }
    });
    proptest::collection::vec(run, 0..12)
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn a_pause_lasts_no_longer_than_the_fixed_limit_or_a_survived_pause(runs in key_runs()) {
        let interruptions = of_runs(&runs);
        let Some(limit) = interruptions.pause_limit(TEN_MINUTES) else {
            return Ok(());
        };
        proptest::prop_assert!(limit <= TEN_MINUTES && !limit.is_zero(), "{limit:?}");
        proptest::prop_assert!(
            interruptions.failed_by_pause.is_none_or(|failures| failures <= 0.0),
            "{interruptions:?}"
        );
        if let Some(survived) = interruptions.survived_pause {
            let longest_survived = (runs.iter())
                .filter(|run| !run.failed)
                .filter_map(|run| run.pauses.iter().max())
                .max();
            proptest::prop_assert_eq!(Some(survived.as_secs()), longest_survived.copied());
            proptest::prop_assert!(limit <= survived, "{limit:?} past {survived:?}");
        }
    }
}
