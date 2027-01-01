use shoal_curves::{Band, Demand, Profile};
use shoal_protocol::runs::CommandKey;

use super::*;

const GIB: u64 = 1 << 30;

fn at(seconds: u64) -> UnixTime {
    UnixTime::from_seconds(1_798_000_000) + Duration::from_secs(seconds)
}

fn of(repository: &str, command: &str) -> RunOf {
    RunOf {
        repository: repository.into(),
        key: RunKey::Command(CommandKey::Named(command.into())),
        arguments: None,
    }
}

fn needing(bytes: u64, minutes: u64) -> Foretold {
    let profile = Profile::flat(bytes);
    let lasts = Some(Duration::from_secs(minutes * 60));
    Foretold {
        need: Need {
            demand: Demand {
                memory: Band {
                    likely: profile.clone(),
                    high: profile,
                },
                millicores: None,
            },
            lasts,
            change: None,
        },
        takes: lasts,
    }
}

/// The forecasts of `waiting`, each made at the start to need 4 GiB for ten
/// minutes.
fn made(waiting: &[RunOf]) -> Forecasts {
    let mut forecasts = Forecasts::default();
    forecasts.keep(waiting);
    while let Some(next) = forecasts.next(at(0)) {
        forecasts.made(&next, at(0), Some(needing(4 * GIB, 10)));
    }
    forecasts
}

fn likely(forecasts: &Forecasts, of: &RunOf) -> Option<u64> {
    let known = forecasts.known(of);
    Some(known.foretold()?.need.demand.memory.likely.highest())
}

/// What a maker would make one after another at `now`.
fn all_due(forecasts: &mut Forecasts, now: UnixTime) -> Vec<RunOf> {
    std::iter::from_fn(|| {
        let next = forecasts.next(now)?;
        forecasts.made(&next, now, Some(needing(4 * GIB, 10)));
        Some(next)
    })
    .collect()
}

#[test]
fn a_build_without_a_forecast_yet_is_not_one_that_nothing_foretells() {
    let test = of("repo", "test");
    let mut forecasts = Forecasts::default();
    assert!(matches!(forecasts.known(&test), Known::NotYet));
    forecasts.keep([&test]);
    assert!(matches!(forecasts.known(&test), Known::NotYet));

    assert_eq!(forecasts.next(at(0)).as_ref(), Some(&test));
    assert!(forecasts.made(&test, at(1), None));

    assert!(matches!(forecasts.known(&test), Known::Unfamiliar));
    assert_eq!(forecasts.age(&test).made, Some(at(1)));
}

#[test]
fn missing_forecasts_come_first_then_those_whose_own_runs_ended() {
    let [lint, test, docs, new] = ["lint", "test", "docs", "new"].map(|name| of("repo", name));
    let elsewhere = of("other", "test");
    let mut forecasts = made(&[lint.clone(), test.clone(), docs.clone(), elsewhere.clone()]);

    forecasts.recorded(&docs, at(10));
    forecasts.keep([&lint, &test, &docs, &elsewhere, &new]);

    assert_eq!(all_due(&mut forecasts, at(20)), [new, docs, lint, test]);
}

#[test]
fn runs_that_end_close_together_renew_a_forecast_once() {
    let test = of("repo", "test");
    let mut forecasts = made(std::slice::from_ref(&test));

    let mut renewed = Vec::new();
    for second in 10..=14 {
        forecasts.recorded(&test, at(second));
        renewed.extend(all_due(&mut forecasts, at(second)));
    }
    assert!(renewed.is_empty(), "{renewed:?}");
    assert_eq!(all_due(&mut forecasts, at(15)), [test]);
    assert_eq!(forecasts.next(at(100)), None);
}

#[test]
fn a_run_that_ends_while_a_forecast_is_made_has_it_made_again() {
    let test = of("repo", "test");
    let mut forecasts = made(std::slice::from_ref(&test));
    forecasts.recorded(&test, at(10));
    assert_eq!(forecasts.next(at(15)).as_ref(), Some(&test));
    forecasts.recorded(&test, at(16));
    forecasts.made(&test, at(17), Some(needing(5 * GIB, 10)));

    assert_eq!(likely(&forecasts, &test), Some(5 * GIB));
    assert_eq!(all_due(&mut forecasts, at(21)), [test]);
}

#[test]
fn only_a_forecast_that_may_change_a_plan_wakes_admission() {
    let test = of("repo", "test");
    let mut forecasts = made(std::slice::from_ref(&test));
    let mut wakes = |foretold| forecasts.made(&test, at(1), foretold);

    assert!(!wakes(Some(needing(4 * GIB + 4096, 10))));
    assert!(wakes(Some(needing(5 * GIB, 10))));
    assert!(wakes(Some(needing(5 * GIB, 12))));
    assert!(wakes(None));
    assert!(!wakes(None));
    assert!(wakes(Some(needing(5 * GIB, 12))));
}

#[test]
fn small_changes_wake_admission_once_they_add_up() {
    let test = of("repo", "test");
    let mut forecasts = made(std::slice::from_ref(&test));
    let woke: Vec<bool> = [103, 106, 109]
        .map(|percent| {
            let foretold = needing(4 * GIB * percent / 100, 10);
            forecasts.made(&test, at(1), Some(foretold))
        })
        .into();
    assert_eq!(woke, [false, true, false]);
    assert_eq!(likely(&forecasts, &test), Some(4 * GIB * 109 / 100));
}

#[test]
fn a_failed_renewal_keeps_what_was_known_and_is_tried_again_later() {
    let (test, new) = (of("repo", "test"), of("repo", "new"));
    let mut forecasts = made(std::slice::from_ref(&test));
    forecasts.keep([&test, &new]);
    forecasts.recorded(&test, at(10));
    for _ in 0..2 {
        let next = forecasts.next(at(20)).expect("both are due");
        forecasts.failed(&next, at(20));
    }

    assert_eq!(likely(&forecasts, &test), Some(4 * GIB));
    assert!(matches!(forecasts.known(&new), Known::NotYet));
    let failed = Some(at(20));
    let made = Some(at(0));
    assert_eq!(forecasts.age(&test), Age { made, failed });
    assert_eq!(forecasts.age(&new), Age { made: None, failed });
    assert_eq!(forecasts.next(at(79)), None);
    assert_eq!(all_due(&mut forecasts, at(80)), [new, test.clone()]);
    assert_eq!(forecasts.age(&test).failed, None);
}

#[test]
fn a_forecast_goes_with_the_last_build_that_waits_for_it() {
    let (test, lint) = (of("repo", "test"), of("repo", "lint"));
    let mut forecasts = made(&[test.clone(), lint.clone()]);
    forecasts.keep([&test, &test]);
    assert_eq!(likely(&forecasts, &test), Some(4 * GIB));
    assert!(!forecasts.made(&lint, at(1), Some(needing(GIB, 1))));
    assert!(matches!(forecasts.known(&lint), Known::NotYet));
}

#[test]
fn the_margin_scales_only_the_room_above_likely_memory() {
    let memory = Band {
        likely: Profile::new(vec![4, 8], 2),
        high: Profile::new(vec![6, 8, 12], 4),
    };
    assert_eq!(with_margin(memory.clone(), 100), memory);
    let halved = with_margin(memory.clone(), 50);
    assert_eq!(halved.likely, memory.likely);
    assert_eq!(halved.high, Profile::new(vec![5, 8, 7], 3));
}
