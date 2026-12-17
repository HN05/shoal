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
