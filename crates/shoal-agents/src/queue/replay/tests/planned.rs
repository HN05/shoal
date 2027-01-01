use super::*;

fn planned(recording: Recording) -> Report {
    let recording = Recording {
        policy: Policy::Planned,
        ..recording
    };
    let report = replay(&recording, PAST_LIMITS, Estimates::Calibrated);
    assert_eq!(report.idled_beside_waits, 0, "{}", report.render());
    report
}

/// A recording of `arrivals`, whose earlier runs held and took what each of
/// them does.
fn foretold(gib: u64, arrivals: Vec<Arrival>) -> Recording {
    let mut history = RunHistory::default();
    let known = arrivals.into_iter().map(|arrival| {
        if arrival.agent() {
            return arrival;
        }
        let key = RunKey::Command(CommandKey::Named(arrival.id.to_string()));
        let runs_for = arrival.runs_for.expect("a build ends");
        let readings = runs_for.as_secs() / shoal_curves::READ_STEP.as_secs();
        let held = arrival.peak / GIB;
        let curve = read_at_a_core(readings as u32, |_| held);
        for run in 0..3 {
            let usage = RunUsage {
                duration: runs_for,
                curve: curve.clone(),
                ..whole(run, arrival.peak)
            };
            history.record(&key, &usage);
        }
        Arrival {
            run: Some(RunOf {
                repository: "repo".into(),
                key,
                arguments: None,
            }),
            curve: RunCurve::of(&curve),
            ..arrival
        }
    });
    let known = known.collect();
    Recording {
        history: HashMap::from([("repo".into(), history)]),
        ..recording(gib, known)
    }
}

fn longest_wait(report: &Report, kind: WaitKind) -> u64 {
    report.waits.by_kind[&kind].max
}

/// Jobs that fit beside the running build arrive every five minutes. Those
/// that would outlast its forecast end, a quarter past the half hour its
/// earlier runs took, wait, so the large build starts by then.
#[test]
fn a_stream_of_later_jobs_leaves_a_booked_build_its_start() {
    let mut arrivals = vec![
        build("lint", 0, 12, minutes(30)),
        build("large", 60, 18, minutes(10)),
    ];
    arrivals.extend((0..20_i64).map(|n| Arrival {
        runs_for: Some(minutes(8)),
        ..job(&format!("job {n}"), 120 + n * 300, 4)
    }));

    let report = planned(foretold(20, arrivals));

    let waited = longest_wait(&report, WaitKind::Command);
    let early = report.waits.by_kind[&WaitKind::Job].p50;
    assert!(waited <= minutes(38).as_secs(), "{}", report.render());
    assert!(early < minutes(10).as_secs(), "{}", report.render());
    assert_eq!((report.unstarted, report.unended), (0, 0));
}

/// Nothing foretells when the unfamiliar build ends, so jobs pass the large
/// one that needs its memory. Once that was held up for as long as it takes,
/// no more do, and it starts when the two that did have ended.
#[test]
fn a_stream_of_later_jobs_delays_a_build_only_until_it_is_overdue() {
    let mut arrivals = vec![build("large", 60, 18, minutes(10))];
    arrivals.extend((0..6_i64).map(|n| Arrival {
        tier: Tier::Finishing,
        runs_for: Some(minutes(20)),
        ..job(&format!("job {n}"), 120 + n * 300, 4)
    }));

    let mut recording = foretold(21, arrivals);
    let unfamiliar = build("unfamiliar", 0, 7, minutes(15));
    recording.arrivals.insert(0, unfamiliar);
    let report = planned(recording);

    let waited = longest_wait(&report, WaitKind::Command);
    assert!(waited <= minutes(27).as_secs(), "{}", report.render());
    let overtaken = report.bookings.overtaken.expect("builds started");
    assert_eq!(overtaken.max, 2, "{}", report.render());
    assert!(report.bookings.held_up.is_some(), "{}", report.render());
}

/// Its forecast gives the build the whole machine, though it needs a
/// twentieth of that. The jobs run until it is due, and it starts then.
#[test]
fn a_build_forecast_to_need_the_whole_machine_starts_beside_a_stream_of_jobs() {
    let mut arrivals = vec![build("overestimated", 60, 20, minutes(6))];
    arrivals.extend((0..20_i64).map(|n| Arrival {
        runs_for: Some(minutes(8)),
        ..job(&format!("job {n}"), n * 300, 4)
    }));
    let mut recording = foretold(20, arrivals);
    let small = read_at_a_core(72, |_| 1);
    recording.arrivals = (recording.arrivals.into_iter())
        .map(|arrival| match arrival.kind {
            WaitKind::Command => Arrival {
                peak: GIB,
                curve: RunCurve::of(&small),
                ..arrival
            },
            _ => arrival,
        })
        .collect();

    let report = planned(recording);

    let waited = longest_wait(&report, WaitKind::Command);
    assert!(waited <= minutes(20).as_secs(), "{}", report.render());
    assert_eq!((report.unstarted, report.unended), (0, 0));
}

#[test]
fn builds_take_the_room_of_a_job_that_the_cpu_holds_back() {
    let arrivals = vec![
        job("running", 0, 4),
        job("held back", 300, 10),
        build("command", 360, 10, minutes(5)),
    ];
    let recording = Recording {
        cpu: Cpu {
            cores: 1,
            agent_millicores: 1000,
        },
        ..foretold(20, arrivals)
    };

    let report = planned(recording);

    let job_waited = longest_wait(&report, WaitKind::Job);
    assert!(job_waited >= minutes(20).as_secs(), "{}", report.render());
    assert_eq!(longest_wait(&report, WaitKind::Command), 0);
}

#[test]
fn a_build_starts_beside_one_forecast_to_be_past_its_peak() {
    let report = planned(builds_past_their_peak(3));

    let waited = longest_wait(&report, WaitKind::Command);
    assert!(waited <= minutes(5).as_secs(), "{}", report.render());
    assert_eq!(report.finished, 2);
}

/// Nothing foretells how long the agent holds its memory, so the build that
/// needs it never starts, and the work behind it runs.
#[test]
fn work_runs_around_a_build_that_an_agent_leaves_no_room_for() {
    let arrivals = vec![
        Arrival {
            peak: 6 * GIB,
            ..launch("agent", 0)
        },
        build("large", 60, 18, minutes(10)),
        build("small", 120, 4, minutes(10)),
    ];

    let report = planned(foretold(20, arrivals));

    assert_eq!(report.finished, 1, "{}", report.render());
    assert_eq!(report.unstarted, 1, "{}", report.render());
}

/// The earlier runs of the job say whether it ends before the booked build
/// starts. What this run turns out to hold and take changes nothing before
/// it starts.
#[test]
fn a_run_s_own_figures_say_nothing_before_it_starts() {
    let waited = |foretold_to_take: u64, takes: u64, holds: u64| {
        let mut recording = foretold(
            20,
            vec![
                build("lint", 0, 12, minutes(30)),
                build("large", 60, 18, minutes(10)),
                Arrival {
                    runs_for: Some(minutes(foretold_to_take)),
                    ..job("job", 120, 4)
                },
            ],
        );
        let own = read_at_a_core(takes as u32 * 12, |_| holds);
        let job = &mut recording.arrivals[2];
        job.runs_for = Some(minutes(takes));
        job.peak = holds * GIB;
        job.curve = RunCurve::of(&own);
        longest_wait(&planned(recording), WaitKind::Job)
    };
    let short = [(2, 1), (8, 4), (60, 7)].map(|(takes, holds)| waited(8, takes, holds));
    let long = [(2, 1), (8, 4), (60, 7)].map(|(takes, holds)| waited(60, takes, holds));
    assert!(short.iter().all(|waited| *waited <= 60), "{short:?}");
    assert!(
        long[0] >= minutes(30).as_secs() && long == [long[0]; 3],
        "{long:?}"
    );
}

fn forecasting_for(forecasting: Duration, recording: Recording) -> Recording {
    Recording {
        reaction: Reaction {
            forecasting,
            ..Reaction::default()
        },
        ..recording
    }
}

/// As after a restart: every build waits, and none has a forecast yet.
#[test]
fn builds_wait_no_longer_for_forecasts_than_those_take_to_make() {
    let builds = || (0..6).map(|n| build(&format!("build {n}"), 0, 3, minutes(10)));
    let each = Duration::from_secs(20);
    let waits = |forecasting| {
        let recording = forecasting_for(forecasting, foretold(20, builds().collect()));
        planned(recording).waits.by_kind[&WaitKind::Command]
    };

    assert_eq!(waits(Duration::ZERO).max, 0);
    let late = waits(each);
    assert!(late.max <= 6 * each.as_secs(), "{late:?}");
}

/// The forecast of the large build takes an hour to make. Until then it counts
/// at its estimate, so it waits for the running build to end rather than start
/// as if it needed nothing.
#[test]
fn a_build_without_a_forecast_yet_counts_at_its_estimate() {
    let arrivals = vec![
        build("lint", 0, 12, minutes(30)),
        build("large", 60, 18, minutes(10)),
    ];
    let recording = forecasting_for(minutes(60), foretold(20, arrivals));

    let report = planned(recording);

    let waited = longest_wait(&report, WaitKind::Command);
    assert!(
        (minutes(28).as_secs()..=minutes(30).as_secs()).contains(&waited),
        "{}",
        report.render()
    );
    assert_eq!((report.stops, report.finished), (0, 2));
}

/// Memory outside Shoal leaves too little for the build's estimate for an
/// hour, so today's admission holds it back. Its earlier runs would have fit
/// all that time.
#[test]
fn time_counts_as_idle_while_no_build_runs_though_a_waiting_one_would_fit() {
    let mut outside = outside(6, 0, |_| 0);
    outside.growth = vec![(at(0), 6 * GIB), (at(3600), 0)];
    let mut recording = Recording {
        outside,
        ..foretold(20, vec![build("small", 0, 4, minutes(10))])
    };
    recording.arrivals[0].estimate = Some(18 * GIB);

    let report = replay(&recording, minutes(120), Estimates::Recorded);

    assert_eq!(report.finished, 1, "{}", report.render());
    let idled = report.idled_beside_waits;
    assert!(
        (minutes(59).as_secs()..=minutes(61).as_secs()).contains(&idled),
        "{}",
        report.render()
    );
}
