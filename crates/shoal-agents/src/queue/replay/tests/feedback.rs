use shoal_daemon_base::run_usage::recorded::Fixture;

use super::*;

/// `recording` under the feedback policy on a machine that answers after ten
/// seconds.
fn feedback(recording: Recording) -> Recording {
    Recording {
        policy: Policy::Feedback,
        reaction: Reaction {
            delay: Duration::from_secs(10),
            ..Reaction::default()
        },
        ..recording
    }
}

fn of_test() -> RunKey {
    RunKey::Command(CommandKey::Named("test".into()))
}

/// The later half of the recorded `test` runs, `gap` seconds apart, on a
/// machine of 16 cores whose work may use `gib` GiB, after the earlier half
/// ran.
fn recorded_tests(gib: u64, gap: i64) -> Recording {
    let runs: Vec<RunUsage> = (Fixture::test_runs().runs.iter())
        .filter(|run| run.whole && !run.oom_killed)
        .map(|run| run.usage())
        .collect();
    let (before, during) = runs.split_at(runs.len() / 2);
    let mut history = RunHistory::default();
    for run in before {
        history.record(&of_test(), run);
    }
    let arrivals = during.iter().enumerate().map(|(n, run)| {
        let space = format!("space {n}");
        Arrival {
            run: Some(RunOf {
                repository: "repo".into(),
                key: of_test(),
                arguments: None,
            }),
            curve: RunCurve::of(&run.curve),
            peak: run.peak_memory,
            ..build(&space, n as i64 * gap, 0, run.duration)
        }
    });
    Recording {
        cpu: Cpu {
            cores: 16,
            agent_millicores: 250,
        },
        history: HashMap::from([("repo".into(), history)]),
        ..recording(gib, arrivals.collect())
    }
}

fn mean_to_end(report: &Report) -> u64 {
    report.completion_mean[&WaitKind::Command]
}

#[test]
fn recorded_builds_end_sooner_by_feedback_than_by_estimates() {
    let recorded = recorded_tests(24, 45);
    let count = recorded.arrivals.len();
    let estimates = replay(&recorded, HORIZON, Estimates::Calibrated);
    let feedback = replay(&feedback(recorded), HORIZON, Estimates::Calibrated);

    assert_eq!(feedback.finished, count, "{}", feedback.render());
    assert!(
        mean_to_end(&feedback) < mean_to_end(&estimates),
        "{}\n{}",
        estimates.render(),
        feedback.render()
    );
}

#[test]
fn a_stopped_frozen_build_leaves_ram_to_the_build_before_it() {
    let recorded = with_swap(25, 0, recorded_tests(24, 0));
    let count = recorded.arrivals.len();

    let report = replay(&feedback(recorded), HORIZON, Estimates::Calibrated);

    assert_eq!(report.finished, count, "{}", report.render());
}

#[test]
fn a_build_still_running_when_the_replay_ends_is_counted_as_never_ended() {
    let recorded = recording(16, vec![build("a", 0, 1, minutes(10))]);

    let report = replay(&recorded, minutes(2), Estimates::Recorded);

    assert_eq!((report.unstarted, report.unended), (0, 1));
}

#[test]
fn a_build_larger_than_the_machine_fails_and_the_next_one_runs() {
    let builds = vec![
        holding(&[1, 20, 1], build("large", 0, 1, minutes(3))),
        holding(&[1, 1, 1], build("small", 0, 1, minutes(3))),
    ];

    let report = replay(
        &feedback(with_swap(16, 0, recording(16, builds))),
        HORIZON,
        Estimates::Recorded,
    );

    assert_eq!(
        (report.too_large, report.finished),
        (1, 1),
        "{}",
        report.render()
    );
    assert_eq!(report.unstarted, 0, "{}", report.render());
}

#[test]
fn an_agent_starts_beside_builds_that_wait_for_memory() {
    let builds = vec![
        holding(&[14; 30], build("large", 0, 1, minutes(30))),
        holding(&[14; 30], build("next", 0, 1, minutes(30))),
        launch("agent", 60),
    ];

    let report = replay(
        &feedback(recording(16, builds)),
        minutes(20),
        Estimates::Recorded,
    );

    let launches = report.waits.by_kind[&WaitKind::Launch];
    assert!(launches.max < 60, "{}", report.render());
}

/// The second build reaches 10 GiB while the first holds 9 of 16.
fn growing_past_the_machine() -> Recording {
    let builds = vec![
        holding(&[9; 6], build("first", 0, 1, minutes(6))),
        holding(&[1, 10, 10], build("second", 0, 1, minutes(3))),
    ];
    let mut history = RunHistory::default();
    history.record(&of_test(), &whole(0, GIB));
    Recording {
        history: HashMap::from([("repo".into(), history)]),
        ..recording(16, builds)
    }
}

#[test]
fn a_stop_loses_what_the_run_did_and_a_slower_answer_loses_more() {
    let stopped = |delay: u64| {
        let mut recording = growing_past_the_machine();
        recording.reaction.delay = Duration::from_secs(delay);
        replay(&recording, HORIZON, Estimates::Recorded)
    };

    let (at_once, later) = (stopped(0), stopped(30));

    assert_eq!(at_once.finished, 2, "{}", at_once.render());
    assert!(at_once.lost_seconds >= 60, "{}", at_once.render());
    assert!(
        later.lost_seconds > at_once.lost_seconds,
        "{}",
        later.render()
    );
}

#[test]
fn a_build_frozen_past_the_pause_limit_starts_over() {
    let ends_after = |first: u64| {
        let long = vec![9; first as usize];
        let builds = vec![
            // Its end shows how fast the machine reacts.
            holding(&[1], build("before", 0, 1, minutes(1))),
            holding(&long, build("first", 120, 1, minutes(first))),
            holding(&[1, 10, 10], build("second", 120, 1, minutes(3))),
        ];
        let mut history = RunHistory::default();
        let steady = RunUsage {
            curve: read_at_a_core(120, |_| 1),
            ..whole(0, GIB)
        };
        history.record(&of_test(), &steady);
        let mut recording = Recording {
            history: HashMap::from([("repo".into(), history)]),
            ..recording(16, builds)
        };
        recording.memory.swap = Some(Swap {
            ram: 16 * GIB,
            disk: 16 * GIB,
            used_percent: 100,
            judges_overlap: true,
        });
        replay(&feedback(recording), HORIZON, Estimates::Recorded)
    };

    let (soon, late) = (ends_after(6), ends_after(30));

    assert_eq!((soon.stops, soon.lost_seconds), (0, 0), "{}", soon.render());
    assert_eq!(late.stops, 1, "{}", late.render());
    assert!(late.lost_seconds >= 60, "{}", late.render());
    assert_eq!((soon.finished, late.finished), (3, 3), "{}", late.render());
}

#[test]
fn a_paused_build_s_pages_leave_ram_and_return_at_the_paging_rate() {
    let urgent = Arrival {
        priority: Priority::URGENT,
        ..build("urgent", 60, 10, minutes(8))
    };
    let paused = |paging: Option<u64>| {
        let builds = vec![build("low", 0, 10, minutes(30)), urgent.clone()];
        let mut recording = with_swap(16, 16, recording(16, builds));
        recording.reaction.paging = paging;
        replay(&recording, HORIZON, Estimates::Recorded)
    };

    let (at_once, slow) = (paused(None), paused(Some(100 << 20)));

    assert_eq!((at_once.pauses, slow.pauses), (1, 1), "{}", slow.render());
    let ended = |report: &Report| report.makespan.expect("work ended");
    // 10 GiB take 102 seconds to return at 100 MiB a second.
    assert!(
        ended(&slow) >= ended(&at_once) + 100,
        "{}\n{}",
        at_once.render(),
        slow.render()
    );
}

#[test]
fn commands_of_one_second_follow_one_another_in_their_order_and_all_run() {
    let short = |id: &str| Arrival {
        id: id.to_owned().into(),
        ..build("a", 60, 1, Duration::ZERO)
    };
    let mut arrivals = vec![short("first"), short("second"), short("third")];

    recording::follow_spaces(&mut arrivals);

    let follows = |arrival: &Arrival| {
        let follows = arrival.follows.as_ref();
        follows.map(|follows| follows.work.to_string())
    };
    let followed: Vec<_> = arrivals.iter().map(follows).collect();
    let expected = [None, Some("first".to_owned()), Some("second".to_owned())];
    assert_eq!(followed, expected);
    let report = replay(&recording(16, arrivals), HORIZON, Estimates::Recorded);
    assert_eq!(report.finished, 3, "{}", report.render());
}

#[test]
fn a_command_follows_the_end_of_the_one_before_it_as_far_apart_as_recorded() {
    let second = Arrival {
        id: "second".to_owned().into(),
        ..build("a", 10 * 60, 1, minutes(1))
    };
    let mut arrivals = vec![
        launch("a", 0),
        build("a", 60, 1, minutes(5)),
        second,
        build("other", 7 * 60, 1, minutes(1)),
    ];

    recording::follow_spaces(&mut arrivals);

    let follows = |index: usize| {
        let follows = arrivals[index].follows.as_ref();
        follows.map(|follows| (follows.work.to_string(), follows.gap))
    };
    assert_eq!(follows(1), Some(("a".to_owned(), minutes(1))));
    assert_eq!(follows(2), Some(("a build".to_owned(), minutes(4))));
    assert_eq!(follows(3), None);

    let mut slowed = recording(16, arrivals);
    let runs = [slowed.arrivals[1].clone(), slowed.arrivals[2].clone()];
    slowed.arrivals = runs.into();
    slowed.arrivals[0].runs_for = Some(minutes(20));
    let report = replay(&slowed, HORIZON, Estimates::Recorded);
    // 20 minutes, the 4 between them and the second's one.
    let makespan = report.makespan.expect("both ended");
    assert!(
        (25 * 60..26 * 60).contains(&makespan),
        "{}",
        report.render()
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Every build ends under the feedback policy, or fails as larger than
    /// the machine, unless the OOM killer or an agent that never ends takes
    /// its memory.
    #[test]
    fn feedback_leaves_no_build_behind(arrivals in arrivals(), delay in 0u64..60, swap in 0u64..16) {
        let builds: Vec<Arrival> = arrivals.into_iter().filter(Arrival::is_run).collect();
        let count = builds.len();
        let mut recording = feedback(with_swap(16, swap, recording(16, builds)));
        recording.reaction.delay = Duration::from_secs(delay);

        let report = replay(&recording, HORIZON, Estimates::Calibrated);

        prop_assert_eq!(report.finished + report.too_large, count, "{}", report.render());
    }
}
