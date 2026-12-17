use proptest::prelude::*;

use super::*;

const GIB: u64 = 1 << 30;

fn minutes(minutes: u64) -> Duration {
    Duration::from_secs(minutes * 60)
}

/// A run that has run `active` minutes and frees `frees` GiB by a stop,
/// whose end and pause nothing predicts.
fn run(id: &str, active: u64, frees: u64) -> Run {
    Run {
        id: id.into(),
        ends_in: None,
        active: minutes(active),
        stop_frees: frees * GIB,
        pause_frees: None,
        kept: Share::NONE,
        pause_risk: Share::NONE,
    }
}

fn ending_in(minutes_left: u64, run: Run) -> Run {
    Run {
        ends_in: Some(minutes(minutes_left)),
        ..run
    }
}

fn pausable(run: Run) -> Run {
    Run {
        pause_frees: Some(run.stop_frees),
        ..run
    }
}

/// A margin of `gib` GiB for `lasts` minutes.
fn margin(gib: u64, lasts: u64) -> Margin {
    Margin {
        bytes: gib * GIB,
        lasts: minutes(lasts),
    }
}

/// An overrun of `gib` GiB within `margin`, of `runs`.
fn overrun(gib: u64, margin: Margin, runs: Vec<Run>) -> Overrun {
    Overrun {
        bytes: gib * GIB,
        margin,
        shedding: false,
        runs,
        others: Vec::new(),
    }
}

#[test]
fn a_run_ending_within_the_margin_rides_the_overrun_out() {
    let runs = vec![ending_in(1, run("near", 20, 4)), run("long", 5, 8)];
    let overrun = overrun(2, margin(4, 2), runs);

    assert_eq!(decide(&overrun), Response::RideOut);
}

#[test]
fn without_a_margin_nothing_rides_out() {
    let runs = vec![ending_in(1, run("near", 20, 4)), run("long", 5, 8)];
    let overrun = overrun(2, Margin::NONE, runs);

    assert_eq!(decide(&overrun), Response::Stop("long".into()));
}

#[test]
fn an_overrun_past_the_margin_does_not_ride_out() {
    let runs = vec![ending_in(1, run("near", 20, 4)), run("long", 5, 8)];
    let overrun = overrun(6, margin(4, 2), runs);

    assert_eq!(decide(&overrun), Response::Stop("long".into()));
}

#[test]
fn an_overrun_whose_work_ends_after_the_margin_does_not_ride_out() {
    let runs = vec![ending_in(5, run("late", 20, 4))];
    let overrun = overrun(2, margin(4, 2), runs);

    assert_eq!(decide(&overrun), Response::Stop("late".into()));
}

#[test]
fn a_build_shedding_concurrency_rides_out_within_the_margin() {
    let overrun = Overrun {
        shedding: true,
        ..overrun(2, margin(4, 2), vec![run("long", 5, 8)])
    };

    assert_eq!(decide(&overrun), Response::RideOut);
}

#[test]
fn a_run_predicted_to_end_within_the_margin_is_spared() {
    let runs = vec![ending_in(1, run("near", 1, 1)), run("old", 30, 3)];
    let overrun = overrun(2, margin(4, 2), runs);

    assert_eq!(decide(&overrun), Response::Stop("old".into()));
}

#[test]
fn past_the_margins_amount_a_run_near_its_end_may_stop() {
    let runs = vec![
        ending_in(1, run("near", 1, 6)),
        ending_in(1, run("soon", 2, 6)),
    ];
    let overrun = overrun(6, margin(4, 2), runs);

    assert_eq!(decide(&overrun), Response::Stop("near".into()));
}

#[test]
fn without_a_margin_a_run_near_its_end_may_stop() {
    let runs = vec![ending_in(1, run("near", 1, 3)), run("old", 30, 3)];
    let overrun = overrun(2, Margin::NONE, runs);

    assert_eq!(decide(&overrun), Response::Stop("near".into()));
}

#[test]
fn the_cheapest_choice_that_frees_enough_wins() {
    let runs = vec![run("old", 30, 3), run("young", 2, 3), run("small", 1, 1)];
    let overrun = overrun(2, Margin::NONE, runs);

    assert_eq!(decide(&overrun), Response::Stop("young".into()));
}

#[test]
fn a_stop_loses_only_what_the_build_tool_does_not_keep() {
    let kept = Run {
        kept: Share::new(0.95),
        ..run("cached", 30, 3)
    };
    let overrun = overrun(2, Margin::NONE, vec![kept, run("young", 5, 3)]);

    assert_eq!(decide(&overrun), Response::Stop("cached".into()));
}

#[test]
fn a_pause_beats_a_stop_where_others_free_room_soon() {
    let others = vec![Ending {
        ends_in: minutes(1),
        frees: 2 * GIB,
    }];
    let overrun = Overrun {
        others,
        ..overrun(2, Margin::NONE, vec![pausable(run("old", 30, 3))])
    };

    assert_eq!(decide(&overrun), Response::Pause("old".into()));
}

#[test]
fn a_pause_that_frees_nothing_never_beats_a_stop() {
    let frozen = Run {
        pause_frees: Some(0),
        ..run("old", 30, 3)
    };
    let others = vec![Ending {
        ends_in: minutes(1),
        frees: 2 * GIB,
    }];
    let overrun = Overrun {
        others,
        ..overrun(2, Margin::NONE, vec![frozen])
    };

    assert_eq!(decide(&overrun), Response::Stop("old".into()));
}

#[test]
fn a_pause_that_would_outlast_its_limit_loses_to_a_stop() {
    let overrun = overrun(2, Margin::NONE, vec![pausable(run("old", 30, 3))]);

    assert_eq!(decide(&overrun), Response::Stop("old".into()));
}

#[test]
fn a_pause_likely_to_fail_loses_to_a_stop_the_tool_survives() {
    let risky = Run {
        kept: Share::new(0.9),
        pause_risk: Share::new(0.8),
        ..pausable(run("old", 30, 3))
    };
    let others = vec![Ending {
        ends_in: minutes(1),
        frees: 2 * GIB,
    }];
    let overrun = Overrun {
        others,
        ..overrun(2, Margin::NONE, vec![risky])
    };

    assert_eq!(decide(&overrun), Response::Stop("old".into()));
}

#[test]
fn where_nothing_frees_enough_the_largest_choice_goes() {
    let runs = vec![run("small", 1, 1), run("larger", 30, 2)];
    let overrun = overrun(4, Margin::NONE, runs);

    assert_eq!(decide(&overrun), Response::Stop("larger".into()));
}

#[test]
fn without_runs_nothing_answers_an_overrun_past_the_margin() {
    let overrun = overrun(6, margin(4, 2), Vec::new());

    assert_eq!(decide(&overrun), Response::Nothing);
}

#[test]
fn a_share_clamps_to_whole_and_none() {
    assert_eq!(Share::new(1.5).get(), 1.0);
    assert_eq!(Share::new(-0.5).get(), 0.0);
    assert_eq!(Share::new(f64::NAN), Share::NONE);
}

/// Runs with ids `0` up, each predicted to end within 20 minutes or not,
/// that ran up to an hour, freeing up to 8 GiB by a stop and maybe a pause.
fn any_runs() -> impl Strategy<Value = Vec<Run>> {
    let run = (
        prop::option::of(0..20u64),
        0..60u64,
        0..8u64,
        prop::option::of(0..8u64),
        (0.0..=1.0f64, 0.0..=1.0f64),
    );
    prop::collection::vec(run, 0..5).prop_map(|runs| {
        (runs.into_iter().enumerate())
            .map(|(id, (ends_in, active, frees, pause, (kept, risk)))| Run {
                id: id.to_string().into(),
                ends_in: ends_in.map(minutes),
                active: minutes(active),
                stop_frees: frees * GIB,
                pause_frees: pause.map(|gib| gib * GIB),
                kept: Share::new(kept),
                pause_risk: Share::new(risk),
            })
            .collect()
    })
}

fn any_overrun() -> impl Strategy<Value = Overrun> {
    let others = prop::collection::vec((0..20u64, 0..8u64), 0..3);
    (
        1..10u64,
        (0..8u64, 0..15u64),
        any::<bool>(),
        any_runs(),
        others,
    )
        .prop_map(
            |(gib, (margin_gib, lasts), shedding, runs, others)| Overrun {
                bytes: gib * GIB,
                margin: margin(margin_gib, lasts),
                shedding,
                runs,
                others: (others.into_iter())
                    .map(|(ends_in, frees)| Ending {
                        ends_in: minutes(ends_in),
                        frees: frees * GIB,
                    })
                    .collect(),
            },
        )
}

/// What `response` frees of `overrun`, none for a ride-out or nothing.
fn freed_by(overrun: &Overrun, response: &Response) -> u64 {
    let run = |id: &QueueEntryId| overrun.runs.iter().find(|run| run.id == *id).unwrap();
    match response {
        Response::Stop(id) => run(id).stop_frees,
        Response::Pause(id) => run(id).pause_frees.unwrap(),
        Response::RideOut | Response::Nothing => 0,
    }
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// A ride-out stays within the margin's amount, and the work it waits
    /// on frees enough within the margin's time, or a build sheds tokens.
    #[test]
    fn a_ride_out_stays_within_the_margin(overrun in any_overrun()) {
        if decide(&overrun) != Response::RideOut {
            return Ok(());
        }
        prop_assert!(!overrun.margin.is_none());
        prop_assert!(overrun.bytes <= overrun.margin.bytes);
        let ends = (overrun.runs.iter())
            .filter_map(|run| Some((run.ends_in?, run.stop_frees)))
            .chain(overrun.others.iter().map(|ending| (ending.ends_in, ending.frees)));
        let freed: u64 = (ends.filter(|(ends_in, _)| *ends_in <= overrun.margin.lasts))
            .map(|(_, frees)| frees)
            .sum();
        prop_assert!(overrun.shedding || freed >= overrun.bytes, "{overrun:?}");
    }

    /// A pause or stop never takes a spared run, a pause only a run that
    /// can pause, and whenever some choice frees enough, the one taken
    /// does.
    #[test]
    fn a_pause_or_stop_frees_enough_where_any_choice_does(overrun in any_overrun()) {
        let response = decide(&overrun);
        if response == Response::RideOut {
            return Ok(());
        }
        let open: Vec<&Run> = (overrun.runs.iter()).filter(|run| !spared(&overrun, run)).collect();
        if let Response::Stop(id) | Response::Pause(id) = &response {
            prop_assert!(open.iter().any(|run| run.id == *id), "{response:?} was spared");
        }
        if let Response::Pause(id) = &response {
            let run = open.iter().find(|run| run.id == *id).unwrap();
            prop_assert!(run.pause_frees.is_some_and(|frees| frees > 0));
        }
        prop_assert_eq!(response == Response::Nothing, open.is_empty());
        let enough = (open.iter())
            .any(|run| run.stop_frees.max(run.pause_frees.unwrap_or(0)) >= overrun.bytes);
        if enough {
            prop_assert!(freed_by(&overrun, &response) >= overrun.bytes, "{overrun:?}");
        }
    }
}
