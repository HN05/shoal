use super::*;
use crate::queue::waits::{Hold, QueueWait, Started, WaitRank};
use proptest::prelude::*;
use shoal_daemon_base::run_usage::RunUsage;
use shoal_protocol::runs::CommandKey;
use shoal_schedule::exclusive::WhenBusy;
use std::collections::BTreeMap;

mod feedback;
mod overlap;

const GIB: u64 = 1 << 30;
const START: i64 = 1_000_000;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(START + seconds)
}

/// A horizon past every limit that time moves in the queue: pauses end and
/// agents settle. A replay of work that cannot all fit runs that long, so
/// one of the full [`HORIZON`] makes a property slow.
const PAST_LIMITS: Duration = Duration::from_secs(3 * 60 * 60);

fn minutes(minutes: u64) -> Duration {
    Duration::from_secs(minutes * 60)
}

/// An agent's launch in a new space of its own, arriving `seconds` in,
/// which holds 1 GiB until the replay ends.
fn launch(name: &str, seconds: i64) -> Arrival {
    Arrival {
        id: name.to_owned().into(),
        kind: WaitKind::Launch,
        repository: None,
        space: Some(name.to_owned().into()),
        priority: Priority::NORMAL,
        tier: Tier::New,
        at: at(seconds),
        light: false,
        run: None,
        estimate: Some(GIB),
        peak: GIB,
        curve: None,
        runs_for: None,
        started_at: at(seconds),
        pooled: false,
        follows: None,
        needs: Vec::new(),
        exclusive: Vec::new(),
    }
}

/// A machine whose work may use `gib` GiB, which is critical past that.
fn memory(gib: u64) -> Memory {
    Memory {
        work: gib * GIB,
        critical: gib * GIB,
        swap: None,
    }
}

/// Cores that no work here fills, so that none slows or waits for the
/// CPU.
const AMPLE_CPU: Cpu = Cpu {
    cores: 1000,
    agent_millicores: 1000,
};

/// A recording of `arrivals` on a machine of `gib` GiB and [`AMPLE_CPU`],
/// without earlier runs.
fn recording(gib: u64, arrivals: Vec<Arrival>) -> Recording {
    Recording {
        memory: memory(gib),
        cpu: AMPLE_CPU,
        load: Load::default(),
        arrivals,
        history: HashMap::new(),
        outside: Outside::default(),
        policy: Policy::default(),
        reaction: Reaction::default(),
    }
}

/// A command of the finishing space `space`, arriving `seconds` in, that
/// holds `gib` GiB for `runs_for`.
fn build(space: &str, seconds: i64, gib: u64, runs_for: Duration) -> Arrival {
    Arrival {
        id: format!("{space} build").into(),
        kind: WaitKind::Command,
        repository: None,
        space: Some(space.to_owned().into()),
        tier: Tier::Finishing,
        estimate: Some(gib * GIB),
        peak: gib * GIB,
        runs_for: Some(runs_for),
        ..launch(space, seconds)
    }
}

/// A finishing build that does not fit books the end of the build running
/// beside it. The agents ranked below it start past it: none waits for
/// memory or for the build.
#[test]
fn agents_start_past_a_build_that_books_its_start() {
    let mut arrivals = vec![build("lint", 0, 2, minutes(240))];
    arrivals.extend((0..8).map(|n| launch(&format!("early {n}"), 0)));
    arrivals.push(build("finishing", 60, 17, minutes(20)));
    arrivals.extend((1..=6).map(|n| launch(&format!("late {n}"), n * 600)));
    let recording = recording(20, arrivals);

    let report = replay(&recording, HORIZON, Estimates::Recorded);

    let commands = report.waits.by_kind[&WaitKind::Command];
    let launches = report.waits.by_kind[&WaitKind::Launch];
    assert_eq!(launches.count, 14);
    // The time between starts alone holds the eight that arrive at once.
    assert!(
        launches.max <= minutes(2).as_secs() && commands.max >= minutes(180).as_secs(),
        "{}",
        report.render()
    );
}

/// Waiting builds keep their tier however long they wait, so a finishing
/// build that arrives later takes the memory first.
#[test]
fn builds_that_waited_for_hours_start_after_a_later_finishing_build() {
    let new = |name: &str, gib, runs_for| Arrival {
        tier: Tier::New,
        ..build(name, 0, gib, runs_for)
    };
    let mut arrivals = vec![new("running", 20, minutes(120))];
    arrivals.extend((0..4).map(|n| new(&format!("new {n}"), 5, minutes(10))));
    arrivals.push(build("finishing", 90 * 60, 18, minutes(10)));
    let recording = recording(20, arrivals);

    let report = replay(&recording, HORIZON, Estimates::Recorded);

    let finishing = report.waits.by_tier[&Tier::Finishing];
    let new = report.waits.by_tier[&Tier::New];
    assert!(
        finishing.max <= minutes(31).as_secs() && new.p50 >= minutes(100).as_secs(),
        "{}",
        report.render()
    );
}

#[test]
fn higher_ranked_work_pauses_a_lower_ranked_command_and_resumes_it() {
    let low = Arrival {
        tier: Tier::New,
        ..build("new", 0, 12, minutes(30))
    };
    let recording = recording(20, vec![low, build("finishing", 60, 12, minutes(8))]);

    let report = replay(&recording, HORIZON, Estimates::Recorded);

    assert_eq!((report.pauses, report.stops), (1, 0), "{}", report.render());
    assert_eq!(report.finished, 2);
    let finishing = report.waits.by_tier[&Tier::Finishing];
    assert!(finishing.max < 60, "{}", report.render());
}

/// The CI job `name`, arriving `seconds` in, counted at 4 GiB as its
/// earlier runs used, that holds `peak` GiB for half an hour.
fn job(name: &str, seconds: i64, peak: u64) -> Arrival {
    Arrival {
        id: name.to_owned().into(),
        kind: WaitKind::Job,
        repository: None,
        run: Some(RunOf {
            repository: "repo".into(),
            key: RunKey::CiJob {
                workflow: "ci.yml".into(),
                name: name.into(),
                labels: vec!["shoal".into()].into(),
            },
            arguments: None,
        }),
        estimate: Some(4 * GIB),
        peak: peak * GIB,
        runs_for: Some(minutes(30)),
        ..launch(name, seconds)
    }
}

/// `arrival` in the repository `repo`, needing `caches`, each with the longest
/// it waits.
fn needing(caches: &[(&str, Option<Duration>)], arrival: Arrival) -> Arrival {
    let needs = caches.iter().map(|&(cache, limit)| Demand {
        cache: cache.to_owned(),
        limit,
    });
    Arrival {
        repository: Some("repo".into()),
        needs: needs.collect(),
        ..arrival
    }
}

/// A warming of `cache`, arriving with the rest, that holds the machine for
/// ten minutes.
fn warming(cache: &str) -> Arrival {
    Arrival {
        id: format!("warm {cache}").into(),
        kind: WaitKind::SeedBuild,
        space: None,
        run: Some(RunOf {
            repository: "repo".into(),
            key: RunKey::SeedBuild {
                cache: cache.to_owned(),
            },
            arguments: None,
        }),
        estimate: Some(12 * GIB),
        peak: 12 * GIB,
        runs_for: Some(minutes(10)),
        ..needing(&[], job("warming", 0, 12))
    }
}

/// The longest wait of each kind of work, in whole minutes.
fn longest_waits(arrivals: Vec<Arrival>) -> BTreeMap<WaitKind, u64> {
    let report = replay(&recording(20, arrivals), HORIZON, Estimates::Recorded);
    (report.waits.by_kind.iter())
        .map(|(kind, waits)| (*kind, waits.max / 60))
        .collect()
}

#[test]
fn work_replays_behind_the_warming_it_waits_for_and_ahead_of_one_it_does_not() {
    let waits = |limit| {
        let job = needing(&[("target", limit)], job("ci", 0, 12));
        let job = Arrival {
            estimate: Some(12 * GIB),
            ..job
        };
        longest_waits(vec![job, warming("target")])
    };
    let patient = waits(None);
    assert_eq!(patient[&WaitKind::SeedBuild], 0);
    assert_eq!(patient[&WaitKind::Job], 10);
    let impatient = waits(Some(Duration::ZERO));
    assert_eq!(impatient[&WaitKind::Job], 0);
    assert_eq!(impatient[&WaitKind::SeedBuild], 30);
}

#[test]
fn each_consumer_of_a_warming_replays_as_long_as_its_own_patience() {
    let consumer = |name: &str, limit| {
        let small = Arrival {
            estimate: Some(GIB),
            ..job(name, 0, 1)
        };
        needing(&[("target", limit)], small)
    };
    let patience = [None, Some(minutes(3))];
    let [patient, impatient] = patience
        .map(|limit| longest_waits(vec![consumer("ci", limit), warming("target")])[&WaitKind::Job]);
    assert_eq!((patient, impatient), (10, 3));
    let both = vec![
        consumer("patient", None),
        consumer("impatient", Some(minutes(3))),
        warming("target"),
    ];
    assert_eq!(longest_waits(both)[&WaitKind::Job], 10);
}

#[test]
fn nested_warmings_replay_one_after_another_without_a_deadlock() {
    let site = Arrival {
        needs: needing(&[("base", None)], job("site", 0, 1)).needs,
        ..warming("site")
    };
    let ci = needing(&[("site", None)], job("ci", 0, 1));
    let waits = longest_waits(vec![ci, site, warming("base")]);
    assert_eq!(waits[&WaitKind::SeedBuild], 10);
    assert_eq!(waits[&WaitKind::Job], 20);
}

/// `arrival` in the repository `repo`, claiming the exclusive `caches`.
fn claiming(caches: &[&str], when_busy: WhenBusy, arrival: Arrival) -> Arrival {
    let exclusive = caches.iter().map(|&cache| Need {
        cache: cache.to_owned(),
        when_busy,
    });
    Arrival {
        exclusive: exclusive.collect(),
        ..needing(&[], arrival)
    }
}

/// The CI job `name`, small enough to run beside any other here.
fn small(name: &str) -> Arrival {
    Arrival {
        estimate: Some(GIB),
        ..job(name, 0, 1)
    }
}

#[test]
fn competing_claims_replay_one_after_another_without_a_deadlock() {
    use WhenBusy::{Temporary, Wait};
    let longest = |arrivals| longest_waits(arrivals)[&WaitKind::Job];
    let crossing = || {
        vec![
            claiming(&["docs", "release"], Wait, small("one")),
            claiming(&["release", "docs"], Wait, small("other")),
        ]
    };
    assert_eq!(longest(crossing()), 30);
    let apart = vec![
        claiming(&["docs"], Wait, small("one")),
        claiming(&["release"], Wait, small("other")),
    ];
    assert_eq!(longest(apart), 0);
    let temporary = vec![
        claiming(&["release"], Wait, small("one")),
        claiming(&["release"], Temporary, small("other")),
    ];
    assert_eq!(longest(temporary), 0);
}

#[test]
fn a_release_replays_ahead_of_a_waiting_warming_and_behind_a_running_one() {
    let warm = || {
        let warming = claiming(&["release"], WhenBusy::Wait, warming("release"));
        Arrival {
            estimate: Some(GIB),
            peak: GIB,
            ..warming
        }
    };
    let release = |seconds| Arrival {
        at: at(seconds),
        ..claiming(&["release"], WhenBusy::Wait, small("release"))
    };
    let ahead = longest_waits(vec![warm(), release(0)]);
    assert_eq!(
        (ahead[&WaitKind::Job], ahead[&WaitKind::SeedBuild]),
        (0, 30)
    );
    let behind = longest_waits(vec![warm(), release(60)]);
    assert_eq!(
        (behind[&WaitKind::Job], behind[&WaitKind::SeedBuild]),
        (9, 0)
    );
}

/// A finishing build pauses the holder of a cache, which another finishing
/// command then waits for as work of a tier between them arrives.
#[test]
fn a_paused_holder_of_a_cache_replays_ahead_of_work_below_the_one_it_holds_up() {
    let holder = Arrival {
        tier: Tier::New,
        ..build("holder", 0, 12, minutes(30))
    };
    let between = Arrival {
        tier: Tier::Started,
        ..build("between", 120, 12, minutes(60))
    };
    let arrivals = vec![
        claiming(&["release"], WhenBusy::Wait, holder),
        build("displacing", 60, 12, minutes(8)),
        claiming(
            &["release"],
            WhenBusy::Wait,
            build("release", 90, 1, minutes(1)),
        ),
        between,
    ];
    let report = replay(&recording(20, arrivals), HORIZON, Estimates::Recorded);

    assert_eq!((report.pauses, report.stops), (1, 0), "{}", report.render());
    let held_up = report.waits.by_tier[&Tier::Finishing].max / 60;
    assert!((30..45).contains(&held_up), "{}", report.render());
}

/// What 2026-12-07 and 2026-12-08 showed: a job that needs more than its
/// estimate, beside one that fits, on a machine with room for both
/// estimates but not both peaks. Each of their earlier runs used 4 GiB.
fn overrunning_job() -> Recording {
    let mut history = RunHistory::default();
    for name in ["lint", "rust"] {
        let key = RunKey::CiJob {
            workflow: "ci.yml".into(),
            name: name.into(),
            labels: vec!["shoal".into()].into(),
        };
        for run in 0..3 {
            history.record(&key, &whole(run, 4 * GIB));
        }
    }
    Recording {
        history: HashMap::from([("repo".into(), history)]),
        ..recording(16, vec![job("lint", 0, 4), job("rust", 60, 14)])
    }
}

#[test]
fn a_job_past_its_recorded_estimate_is_stopped_again_at_that_estimate() {
    let report = replay(&overrunning_job(), HORIZON, Estimates::Recorded);

    let rust = report.protection.runs["repo: ci.yml rust on shoal"];
    assert!(rust.repeated >= 1, "{}", report.render());
    assert_eq!(rust.repeated, rust.stops - 1, "{}", report.render());
    assert_eq!(report.finished, 2);
    let text = report.render();
    let line = format!(
        "repo: ci.yml rust on shoal: {} ({} repeated)",
        rust.stops, rust.repeated
    );
    assert!(text.contains(&line), "{text}");
}

#[test]
fn a_calibrated_job_is_stopped_once_and_runs_once_its_raised_estimate_fits() {
    let report = replay(&overrunning_job(), HORIZON, Estimates::Calibrated);

    let rust = report.protection.runs["repo: ci.yml rust on shoal"];
    assert_eq!((rust.stops, rust.repeated), (1, 0), "{}", report.render());
    assert_eq!(report.finished, 2);
}

/// A stop raises the estimate of the stopped arrival's rerun, as the
/// daemon raises a request's reruns, and no other arrival's.
#[test]
fn a_replayed_stop_raises_only_its_own_arrival_s_reruns() {
    let recorded = overrunning_job();
    let mut estimator = estimator::Estimator::new(Estimates::Calibrated, recorded.history);
    let stopped = job("rust", 60, 14);
    let later = Arrival {
        id: "rust later".to_owned().into(),
        ..job("rust", 120, 4)
    };
    let ended = estimator::Ended::Protection {
        held: 12 * GIB,
        shortfall: None,
    };
    let at = UnixTime::from_seconds(600);
    estimator.ended(&stopped, Some(4 * GIB), (at, minutes(9)), ended);

    let rerun = estimator.estimate(&stopped).unwrap().memory;
    assert!(rerun >= 12 * GIB, "{rerun}");
    let other = estimator.estimate(&later).unwrap().memory;
    assert!(other < 12 * GIB, "{other}");
}

/// A curve read every [`shoal_curves::READ_STEP`] for 20 minutes: 8 GiB
/// over its first 2, then 1 GiB, at a core throughout.
fn past_its_peak() -> shoal_curves::Curve {
    read_at_a_core(240, |reading| if reading <= 24 { 8 } else { 1 })
}

/// A curve of `readings` read every [`shoal_curves::READ_STEP`], each
/// holding the GiB `gib_at` gives it, at a core throughout.
fn read_at_a_core(readings: u32, gib_at: impl Fn(u32) -> u64) -> shoal_curves::Curve {
    let mut recording = shoal_curves::Recording::new(shoal_curves::READ_STEP);
    for reading in 1..=readings {
        let gib = gib_at(reading);
        recording.record(shoal_curves::Reading {
            at: shoal_curves::READ_STEP * reading,
            memory: gib * GIB,
            cpu: Some(shoal_curves::Cpu::Cores(1.0)),
            concurrency: None,
            programs: Default::default(),
            fifo: shoal_curves::FifoUse::Unknown,
        });
    }
    recording.curve()
}

/// Two builds of `test` a minute apart on a machine of 12 GiB, each
/// estimated at 8 GiB and running as [`past_its_peak`], beside the
/// `earlier` runs of `test` before them.
fn builds_past_their_peak(earlier: usize) -> Recording {
    let key = RunKey::Command(CommandKey::Named("test".into()));
    let mut history = RunHistory::default();
    for run in 0..earlier {
        let curve = past_its_peak();
        let usage = RunUsage {
            duration: minutes(20),
            curve,
            ..whole(run as i64, 8 * GIB)
        };
        history.record(&key, &usage);
    }
    let of_test = |space: &str, seconds: i64| Arrival {
        run: Some(RunOf {
            repository: "repo".into(),
            key: key.clone(),
            arguments: None,
        }),
        curve: RunCurve::of(&past_its_peak()),
        ..build(space, seconds, 8, minutes(20))
    };
    Recording {
        history: HashMap::from([("repo".into(), history)]),
        ..recording(12, vec![of_test("a", 0), of_test("b", 60)])
    }
}

#[test]
fn a_running_build_counts_at_its_prediction_past_its_peak_so_the_next_starts_beside_it() {
    let predicted = replay(&builds_past_their_peak(3), HORIZON, Estimates::Recorded);
    let unpredicted = replay(&builds_past_their_peak(0), HORIZON, Estimates::Recorded);

    let wait = |report: &Report| report.waits.by_kind[&WaitKind::Command].max;
    assert!(
        wait(&predicted) <= minutes(5).as_secs(),
        "{}",
        predicted.render()
    );
    assert!(
        wait(&unpredicted) >= minutes(18).as_secs(),
        "{}",
        unpredicted.render()
    );
}

/// A recorded wait keeps its memory and takes the duration calibration
/// predicts from the runs of its key, and work that calibration does not
/// time takes its recorded run's length.
#[test]
fn replayed_work_takes_its_duration_from_calibration_else_its_recorded_run() {
    let timed = builds_past_their_peak(3);
    let untimed = builds_past_their_peak(0);
    let arrival = Arrival {
        runs_for: Some(minutes(45)),
        ..timed.arrivals[0].clone()
    };
    let estimate = |recording: &Recording, estimates| {
        estimator::Estimator::new(estimates, recording.history.clone()).estimate(&arrival)
    };

    let calibrated = estimate(&timed, Estimates::Calibrated);
    let recorded = estimate(&timed, Estimates::Recorded);
    let untimed = estimate(&untimed, Estimates::Recorded);

    let runs_for = |estimate: Option<shoal_protocol::runs::Estimate>| {
        estimate.and_then(|estimate| estimate.runs_for())
    };
    assert!(runs_for(calibrated) < Some(minutes(45)), "{calibrated:?}");
    assert_eq!(runs_for(recorded), runs_for(calibrated));
    assert_eq!(recorded.map(|estimate| estimate.memory), Some(8 * GIB));
    assert_eq!(runs_for(untimed), Some(minutes(45)));
}

/// The long build's earlier runs took 20 minutes, so admission predicts it
/// to end then, but this run takes 45. Once it runs past its prediction,
/// the head books it to run as long again as it has overrun, so the short
/// build behind the head passes by ending first.
#[test]
fn short_work_passes_a_booking_past_a_build_that_overran_its_prediction() {
    let mut recording = builds_past_their_peak(3);
    let long = Arrival {
        run: recording.arrivals[0].run.clone(),
        ..build("long", 0, 8, minutes(45))
    };
    let short = Arrival {
        tier: Tier::New,
        ..build("short", 33 * 60, 1, minutes(1))
    };
    recording.arrivals = vec![long, build("head", 60, 8, minutes(10)), short];

    let report = replay(&recording, HORIZON, Estimates::Calibrated);

    let behind = report.waits.held.get(&WaitReason::Booking).copied();
    assert!(behind.is_none(), "{}", report.render());
}

/// Memory outside Shoal on a machine the user works at, `seconds` in: each
/// hour it climbs by 6 GiB over 20 minutes, then falls back.
fn working_outside(seconds: i64) -> u64 {
    let phase = seconds.rem_euclid(3600) as u64;
    match phase < 1200 {
        true => 6 * GIB * phase / 1200,
        false => 0,
    }
}

/// What memory outside Shoal did over `hours` from the first arrival, as
/// `outside` says it grew, with the origins of the `before` hours ahead of
/// it.
fn outside(before: i64, hours: i64, outside: fn(i64) -> u64) -> Outside {
    let mut series = crate::outside_memory::Series::default();
    let gap = Duration::from_secs(30);
    let readings = (-before * 3600..0).step_by(10);
    let before = (readings.into_iter())
        .flat_map(|seconds| series.observe(at(seconds), Some(outside(seconds)), gap))
        .collect();
    let growth = ((0..hours * 3600).step_by(10))
        .map(|seconds| (at(seconds), outside(seconds)))
        .collect();
    Outside { before, growth }
}

/// A lone CI job, as `fedora-henrik` admitted and stopped again and again
/// on 2026-12-08, on a machine whose work may use 16 GiB, critical past
/// 17 GiB, where memory outside Shoal grows as `outside` says. The job
/// holds its 12 GiB estimate for half an hour.
fn job_beside(outside: Outside) -> Recording {
    let rust = Arrival {
        estimate: Some(12 * GIB),
        ..job("rust", 0, 12)
    };
    Recording {
        memory: Memory {
            critical: 17 * GIB,
            ..memory(16)
        },
        outside,
        ..recording(16, vec![rust])
    }
}

#[test]
fn a_job_that_fits_only_while_outside_memory_stays_flat_is_stopped_without_its_history() {
    let recording = job_beside(outside(0, 1, working_outside));

    let report = replay(&recording, minutes(60), Estimates::Recorded);

    assert!(report.protection.stops() >= 1, "{}", report.render());
}

#[test]
fn outside_memory_s_margin_holds_back_a_job_rather_than_let_it_be_stopped() {
    let recording = job_beside(outside(6, 6, working_outside));

    let report = replay(&recording, minutes(60), Estimates::Recorded);

    assert_eq!(report.protection.stops(), 0, "{}", report.render());
    assert_eq!(report.finished, 0, "{}", report.render());
}

#[test]
fn outside_growth_after_the_last_start_still_stops_an_agent() {
    // An agent that runs without end, beside memory outside Shoal that
    // grows by 8 GiB half an hour later.
    let agent = Arrival {
        estimate: Some(10 * GIB),
        peak: 10 * GIB,
        ..launch("agent", 0)
    };
    let recording = Recording {
        outside: Outside {
            before: Vec::new(),
            growth: vec![(at(0), 0), (at(1800), 8 * GIB)],
        },
        ..recording(16, vec![agent])
    };

    let report = replay(&recording, minutes(60), Estimates::Recorded);

    assert!(report.protection.stops() >= 1, "{}", report.render());
}

#[test]
fn outside_growth_between_two_steps_still_stops_an_agent() {
    let agent = Arrival {
        estimate: Some(10 * GIB),
        peak: 10 * GIB,
        ..launch("agent", 0)
    };
    let recording = Recording {
        outside: Outside {
            before: Vec::new(),
            growth: vec![(at(0), 0), (at(1801), 8 * GIB)],
        },
        ..recording(16, vec![agent])
    };

    let report = replay(&recording, minutes(60), Estimates::Recorded);

    assert!(report.protection.stops() >= 1, "{}", report.render());
}

#[test]
fn a_job_held_beside_outside_memory_starts_and_finishes_once_it_falls() {
    // Outside memory reads 6 GiB above its steady history at first, which
    // leaves too little beside it for the job, and falls back an hour in.
    let held_back = |falls: bool| {
        let mut outside = outside(6, 0, |_| 0);
        outside.growth = vec![(at(0), 6 * GIB)];
        outside.growth.extend(falls.then(|| (at(3600), 0)));
        replay(&job_beside(outside), minutes(120), Estimates::Recorded)
    };

    let stays = held_back(false);
    assert_eq!(stays.finished, 0, "{}", stays.render());
    let falls = held_back(true);
    assert_eq!(falls.protection.stops(), 0, "{}", falls.render());
    assert_eq!(falls.finished, 1, "{}", falls.render());
}

#[test]
fn a_job_beside_steady_outside_memory_runs_whole() {
    let recording = job_beside(outside(6, 6, |_| 0));

    let report = replay(&recording, minutes(60), Estimates::Recorded);

    assert_eq!(report.protection.stops(), 0, "{}", report.render());
    assert_eq!(report.finished, 1, "{}", report.render());
}

/// A CI job whose runs mostly peak at 6 GiB and one in five at 30 GiB:
/// a 6 GiB median and a margin of about 24 GiB, which pass the 24 GiB its
/// machine's work may use, on a machine the user works at, which keeps a
/// margin for memory outside Shoal. The job peaks at `peak` GiB this time,
/// and the machine is critical past 24 GiB.
fn noisy_job_on_a_desktop(peak: u64) -> Recording {
    let key = RunKey::CiJob {
        workflow: "ci.yml".into(),
        name: "rust".into(),
        labels: vec!["shoal".into()].into(),
    };
    let mut history = RunHistory::default();
    for run in 0..20 {
        let peak = if run % 5 == 4 { 30 } else { 6 };
        history.record(&key, &whole(run, peak * GIB));
    }
    Recording {
        history: HashMap::from([("repo".into(), history)]),
        outside: outside(6, 0, working_outside),
        ..recording(24, vec![job("rust", 0, peak)])
    }
}

/// What desktop showed on 2026-12-16: with no build running, the job's
/// estimate never fit beside memory outside Shoal and its margin, so it
/// waited for good. Its median fits, so its margin gives way.
#[test]
fn an_idle_machine_runs_a_job_whose_margin_alone_passes_its_room() {
    let report = replay(
        &noisy_job_on_a_desktop(6),
        PAST_LIMITS,
        Estimates::Calibrated,
    );

    assert_eq!(report.finished, 1, "{}", report.render());
    assert_eq!(report.protection.stops(), 0, "{}", report.render());
}

/// A job started with its margin given way that protection stops past the
/// room it had raises its estimate past that room, so it waits rather than
/// start again where it was stopped.
#[test]
fn a_job_stopped_past_the_room_its_margin_gave_way_to_waits_rather_than_rerun() {
    let report = replay(
        &noisy_job_on_a_desktop(26),
        PAST_LIMITS,
        Estimates::Calibrated,
    );

    let rust = report.protection.runs["repo: ci.yml rust on shoal"];
    assert_eq!((rust.stops, rust.repeated), (1, 0), "{}", report.render());
    assert_eq!(report.finished, 0, "{}", report.render());
}

/// Three hour-long builds of one command, whose runs mostly peak at 4 GiB
/// and one in five at 10 GiB, a 4 GiB median and a margin of about 6 GiB,
/// on a machine whose work may use 24 GiB. Each peaks at 4 GiB.
fn three_noisy_builds() -> Recording {
    let key = RunKey::Command(CommandKey::Named("test".into()));
    let mut history = RunHistory::default();
    for run in 0..20 {
        let peak = if run % 5 == 4 { 10 } else { 4 };
        history.record(&key, &whole(run, peak * GIB));
    }
    let build = |space: &str| Arrival {
        run: Some(RunOf {
            repository: "repo".into(),
            key: key.clone(),
            arguments: None,
        }),
        ..build(space, 0, 4, minutes(60))
    };
    Recording {
        history: HashMap::from([("repo".into(), history)]),
        ..recording(24, vec![build("a"), build("b"), build("c")])
    }
}

/// Summed, their margins leave room for two at once, and the third waits
/// an hour while the machine holds 8 GiB. Pooled, all three run together.
#[test]
fn builds_beside_running_builds_pool_their_margins_and_run_together() {
    let report = replay(&three_noisy_builds(), PAST_LIMITS, Estimates::Calibrated);

    let commands = report.waits.by_kind[&WaitKind::Command];
    assert!(commands.max < minutes(5).as_secs(), "{}", report.render());
    assert_eq!(report.finished, 3, "{}", report.render());
    assert_eq!(report.protection.stops(), 0, "{}", report.render());
}

/// On a machine whose work may use 16 GiB, the pooled margin of the three
/// leaves room for one beside the others only where free swap on disk
/// holds it.
#[test]
fn free_swap_holds_the_margins_of_running_builds_so_more_run_together() {
    let small = Recording {
        memory: memory(16),
        ..three_noisy_builds()
    };
    let without_swap = replay(&small, PAST_LIMITS, Estimates::Calibrated);
    let with_swap = replay(
        &with_swap(16, 16, small),
        PAST_LIMITS,
        Estimates::Calibrated,
    );

    let wait = |report: &Report| report.waits.by_kind[&WaitKind::Command].max;
    assert!(
        wait(&without_swap) >= minutes(50).as_secs(),
        "{}",
        without_swap.render()
    );
    assert!(
        wait(&with_swap) < minutes(5).as_secs(),
        "{}",
        with_swap.render()
    );
    assert_eq!(with_swap.protection.stops(), 0, "{}", with_swap.render());
}

/// Protection stops the lowest-ranked work first, as the daemon's stop
/// order says: a new agent before a finishing build that passed its
/// estimate.
#[test]
fn protection_stops_a_new_agent_before_a_finishing_build() {
    let agent = Arrival {
        estimate: Some(2 * GIB),
        peak: 2 * GIB,
        ..launch("new", 0)
    };
    let finishing = Arrival {
        estimate: Some(4 * GIB),
        ..build("finishing", 60, 9, minutes(30))
    };

    // Past the warning at 8 GiB, the stopped agent waits for the build's end.
    let recording = Recording {
        memory: Memory {
            work: 8 * GIB,
            ..memory(10)
        },
        ..recording(10, vec![agent, finishing])
    };

    let report = replay(&recording, HORIZON, Estimates::Recorded);

    assert_eq!(report.protection.agents, 1, "{}", report.render());
    assert!(report.protection.runs.is_empty(), "{}", report.render());
    assert_eq!(report.finished, 1);
}

/// A review protection stopped runs again from its start, as a command
/// does, rather than taking up where it stopped as an agent does.
#[test]
fn protection_reruns_a_stopped_review_from_its_start() {
    let review = Arrival {
        kind: WaitKind::Review,
        estimate: Some(4 * GIB),
        peak: 4 * GIB,
        runs_for: Some(minutes(30)),
        ..launch("review", 0)
    };
    let finishing = Arrival {
        estimate: Some(4 * GIB),
        ..build("finishing", 20 * 60, 9, minutes(30))
    };

    let report = replay(
        &recording(10, vec![review, finishing]),
        HORIZON,
        Estimates::Recorded,
    );

    assert!(report.protection.agents >= 1, "{}", report.render());
    assert_eq!(report.finished, 2);
    // The build ends 50 minutes in; the review's whole run follows it.
    assert!(
        report.seconds >= minutes(80).as_secs(),
        "{}",
        report.render()
    );
}

/// A recording of `arrivals` on a machine of 20 GiB and `cores` cores,
/// whose agents each load a core.
fn on_cores(cores: u32, arrivals: Vec<Arrival>) -> Recording {
    Recording {
        cpu: Cpu {
            cores,
            agent_millicores: 1000,
        },
        ..recording(20, arrivals)
    }
}

/// `arrival` using `cores` cores throughout its recorded run.
fn using(cores: u32, arrival: Arrival) -> Arrival {
    Arrival {
        curve: Some(RunCurve::steady(cores * 1000)),
        ..arrival
    }
}

/// How long after the first arrival the last run of `recording` ended.
fn replayed_for(recording: &Recording) -> Duration {
    Duration::from_secs(replay(recording, HORIZON, Estimates::Recorded).seconds)
}

/// `arrival` holding each of `gib` in turn, a minute each, its peak the
/// most of them.
fn holding(gib: &[u64], arrival: Arrival) -> Arrival {
    let memory = gib.iter().map(|gib| gib * GIB).collect();
    Arrival {
        curve: Some(RunCurve::of_memory(minutes(1), memory)),
        peak: gib.iter().max().map_or(0, |gib| gib * GIB),
        runs_for: Some(minutes(gib.len() as u64)),
        ..arrival
    }
}

#[test]
fn a_run_holds_what_its_curve_recorded_and_counts_its_overrun_past_its_estimate() {
    let builds = vec![
        holding(&[1, 6, 1, 1], build("a", 0, 6, minutes(4))),
        holding(&[1, 1, 6, 1], build("b", 0, 4, minutes(4))),
    ];

    let report = replay(&recording(20, builds), HORIZON, Estimates::Recorded);

    // Both run at once: 7 GiB for two minutes and 2 GiB for two, though
    // their peaks sum to 12.
    let used = report.usage.mean.overall.expect("work ran");
    assert!((0.2..0.25).contains(&used.memory), "{}", report.render());
    // b held 2 GiB past its 4 GiB estimate for a minute.
    assert_eq!(report.overruns.runs, 1, "{}", report.render());
    let over = report.overruns.byte_seconds / u128::from(GIB);
    assert!((110..=130).contains(&over), "{}", report.render());
}

/// `recording` on a machine whose RAM holds `ram` GiB of running work,
/// with `disk` GiB of swap on disk.
fn with_swap(ram: u64, disk: u64, recording: Recording) -> Recording {
    let swap = Swap {
        ram: ram * GIB,
        disk: disk * GIB,
        used_percent: 100,
        judges_overlap: true,
    };
    Recording {
        memory: Memory {
            swap: Some(swap),
            ..recording.memory
        },
        ..recording
    }
}

/// A build of 4 GiB for ten minutes beside one that reaches 10 GiB a
/// minute into each start, on a machine whose work may use 16 GiB.
fn build_reaching_ten_beside_four() -> Recording {
    let builds = vec![
        build("a", 0, 4, minutes(10)),
        holding(&[2, 10, 2], build("b", 0, 4, minutes(3))),
    ];
    recording(16, builds)
}

#[test]
fn the_oom_killer_kills_the_run_holding_the_most_once_ram_and_swap_are_full() {
    let recording = with_swap(10, 2, build_reaching_ten_beside_four());

    let report = replay(&recording, HORIZON, Estimates::Recorded);

    // b's 10 GiB beside a's 4 pass the 10 of RAM and the 2 of swap, until
    // a ends.
    assert!(report.oom_kills >= 2, "{}", report.render());
    assert_eq!(report.finished, 2, "{}", report.render());
    assert_eq!(report.protection.stops(), 0, "{}", report.render());
}

#[test]
fn a_run_past_ram_swaps_while_swap_has_room_and_counts_its_time_there() {
    let recording = with_swap(10, 8, build_reaching_ten_beside_four());

    let report = replay(&recording, HORIZON, Estimates::Recorded);

    assert_eq!(report.oom_kills, 0, "{}", report.render());
    assert_eq!(report.finished, 2, "{}", report.render());
    // 4 GiB past RAM for b's minute at 10 GiB.
    let past_ram = report.past_ram / u128::from(GIB);
    assert!((200..=280).contains(&past_ram), "{}", report.render());
}

#[test]
fn runs_past_ram_slow_to_ram_s_share_of_what_they_hold() {
    let builds = vec![
        using(1, build("a", 0, 8, minutes(10))),
        using(1, build("b", 0, 8, minutes(10))),
    ];
    let in_ram = replayed_for(&on_cores(16, builds.clone()));
    let past_ram = replayed_for(&with_swap(12, 20, on_cores(16, builds)));

    assert!(in_ram <= minutes(11), "{in_ram:?}");
    // 12 GiB of RAM for the 16 they hold: three quarters of their pace.
    assert!(
        (minutes(13)..=minutes(14)).contains(&past_ram),
        "{past_ram:?}"
    );
}

/// Two CI jobs that each hold their estimated 8 GiB on four of the eight
/// cores for ten minutes, and a third that arrives two minutes in, on a
/// machine whose work may use 24 GiB. RAM holds 12 GiB of the 16 the first
/// two hold, so they wait on swap for a quarter of their time. The machine
/// reads that wait as idle CPU, below the 80% at which the third waits.
#[test]
fn runs_waiting_on_swap_leave_their_cpu_idle_so_a_job_starts_beside_them() {
    let busy_job = |name: &str, seconds: i64, gib: u64| Arrival {
        estimate: Some(gib * GIB),
        runs_for: Some(minutes(10)),
        ..using(4, job(name, seconds, gib))
    };
    let jobs = vec![
        busy_job("a", 0, 8),
        busy_job("b", 0, 8),
        busy_job("c", 120, 1),
    ];
    let machine = Recording {
        memory: memory(24),
        ..on_cores(8, jobs)
    };
    let in_ram = replay(&machine, HORIZON, Estimates::Recorded);
    let swapping = replay(&with_swap(12, 20, machine), HORIZON, Estimates::Recorded);

    let longest_wait = |report: &Report| report.waits.by_kind[&WaitKind::Job].max;
    assert!(
        longest_wait(&in_ram) >= minutes(7).as_secs(),
        "{}",
        in_ram.render()
    );
    assert!(
        longest_wait(&swapping) < minutes(2).as_secs(),
        "{}",
        swapping.render()
    );
}

/// Three builds of a command whose runs hold 7 GiB for five minutes, under
/// `load`, on a machine whose work may use the 16 GiB of its RAM, beside
/// 16 GiB of swap.
fn three_builds_under(load: Load) -> Recording {
    let key = RunKey::Command(CommandKey::Named("test".into()));
    let curve = read_at_a_core(60, |_| 7);
    let mut history = RunHistory::default();
    for run in 0..3 {
        let usage = RunUsage {
            duration: minutes(5),
            curve: curve.clone(),
            ..whole(run, 7 * GIB)
        };
        history.record(&key, &usage);
    }
    let build = |space: &str| Arrival {
        run: Some(RunOf {
            repository: "repo".into(),
            key: key.clone(),
            arguments: None,
        }),
        curve: RunCurve::of(&curve),
        ..build(space, 0, 7, minutes(5))
    };
    let recording = Recording {
        load,
        memory: Memory {
            critical: 40 * GIB,
            ..memory(16)
        },
        history: HashMap::from([("repo".into(), history)]),
        ..on_cores(16, vec![build("a"), build("b"), build("c")])
    };
    with_swap(16, 16, recording)
}

/// How many runs of `test` a replay counts past their forecast, of those it
/// counts, with arguments and without, after three earlier runs of 7 GiB of
/// each. Every one of `runs` starts at once and holds its GiB, with or
/// without arguments, and leaves readings where `read`.
fn past_forecast(runs: &[(u64, bool)], read: bool) -> [(usize, usize); 2] {
    let key = RunKey::Command(CommandKey::Named("test".into()));
    let mut history = RunHistory::default();
    for run in 0..6 {
        let usage = RunUsage {
            duration: minutes(5),
            curve: read_at_a_core(60, |_| 7),
            arguments: Some(run % 2 == 0),
            ..whole(run, 7 * GIB)
        };
        history.record(&key, &usage);
    }
    let arrivals = runs
        .iter()
        .enumerate()
        .map(|(at, (gib, arguments))| Arrival {
            run: Some(RunOf {
                repository: "repo".into(),
                key: key.clone(),
                arguments: Some(*arguments),
            }),
            curve: read
                .then(|| RunCurve::of(&read_at_a_core(60, |_| *gib)))
                .flatten(),
            ..build(&format!("run {at}"), 0, *gib, minutes(5))
        });
    let recording = Recording {
        memory: memory(64),
        history: HashMap::from([("repo".into(), history)]),
        ..on_cores(16, arrivals.collect())
    };

    let report = replay(&recording, HORIZON, Estimates::Recorded);

    let forecasts = report.command_forecasts;
    assert_eq!(forecasts.unknown, Passed::default());
    [forecasts.with_arguments, forecasts.without_arguments].map(|group| (group.passed, group.runs))
}

#[test]
fn a_replay_counts_the_commands_past_their_forecasts_by_whether_they_had_arguments() {
    let runs = [(7, true), (12, true), (7, false)];

    assert_eq!(past_forecast(&runs, true), [(1, 2), (0, 1)]);
}

#[test]
fn a_command_s_forecast_is_the_one_it_started_with() {
    assert_eq!(past_forecast(&[(12, true); 3], true), [(3, 3), (0, 0)]);
}

#[test]
fn a_command_nothing_read_says_nothing_of_its_forecast() {
    assert_eq!(past_forecast(&[(12, true)], false), [(0, 0), (0, 0)]);
}

#[test]
fn a_full_machine_plans_work_past_its_room_into_free_swap() {
    let balanced = replay(
        &three_builds_under(Load::Balanced),
        HORIZON,
        Estimates::Recorded,
    );
    let full = replay(
        &three_builds_under(Load::Full),
        HORIZON,
        Estimates::Recorded,
    );

    let longest_wait = |report: &Report| report.waits.by_kind[&WaitKind::Command].max;
    let five_minutes = minutes(5).as_secs();
    assert!(
        longest_wait(&balanced) >= five_minutes,
        "{}",
        balanced.render()
    );
    assert!(longest_wait(&full) < five_minutes, "{}", full.render());
    assert!(full.past_ram > 0, "{}", full.render());
}

/// A build counted at 12 GiB that holds 2 GiB for twenty minutes on a
/// core, and the `next` work a minute later, under `load` on a machine of
/// `cores` cores whose work may use `gib` GiB, beside 16 GiB of swap.
fn beside_an_unused_reservation(
    load: Load,
    (cores, gib): (u32, u64),
    next: Vec<Arrival>,
) -> Recording {
    let reserving = using(1, holding(&[2; 20], build("reserving", 0, 12, minutes(20))));
    let recording = Recording {
        load,
        memory: memory(gib),
        ..on_cores(cores, [vec![reserving], next].concat())
    };
    with_swap(gib, 16, recording)
}

/// How long `recording`'s work of `kind` waited at most.
fn longest_wait(recording: &Recording, kind: WaitKind) -> (u64, Report) {
    let report = replay(recording, HORIZON, Estimates::Recorded);
    (report.waits.by_kind[&kind].max, report)
}

#[test]
fn idle_cores_of_a_full_machine_lend_a_running_build_s_unused_reservation_to_builds() {
    let next = || using(1, build("next", 60, 9, minutes(5)));
    let under = |load, cores| beside_an_unused_reservation(load, (cores, 20), vec![next()]);
    let most = minutes(1).as_secs();
    let least = minutes(18).as_secs();

    let (idle_full, report) = longest_wait(&under(Load::Full, 4), WaitKind::Command);
    assert!(idle_full <= most, "{}", report.render());
    let (balanced, report) = longest_wait(&under(Load::Balanced, 4), WaitKind::Command);
    assert!(balanced >= least, "{}", report.render());
    let (busy_full, report) = longest_wait(&under(Load::Full, 1), WaitKind::Command);
    assert!(busy_full >= least, "{}", report.render());
}

#[test]
fn an_agent_starts_at_once_and_holds_no_build_s_share_of_idle_cores() {
    let next = using(1, build("next", 61, 9, minutes(5)));
    let urgent = Arrival {
        priority: Priority::URGENT,
        ..launch("agent", 60)
    };
    let both = beside_an_unused_reservation(Load::Full, (4, 13), vec![urgent, next]);

    for kind in [WaitKind::Launch, WaitKind::Command] {
        let (waited, report) = longest_wait(&both, kind);
        assert!(waited <= minutes(1).as_secs(), "{}", report.render());
    }
}

/// A build of 8 GiB for ten minutes beside one counted at 4 GiB that holds
/// each of `gib` for a minute, a minute into its run, under `load`. The
/// machine's work may use 16 GiB before memory is critical, of 20 GiB of
/// RAM, beside 16 GiB of swap.
fn overrun_of(gib: &[u64], load: Load) -> Recording {
    let held: Vec<u64> = std::iter::once(4)
        .chain(gib.iter().copied())
        .chain([4])
        .collect();
    let builds = vec![
        build("a", 0, 8, minutes(10)),
        holding(&held, build("b", 0, 4, minutes(1))),
    ];
    with_swap(
        20,
        16,
        Recording {
            load,
            ..recording(16, builds)
        },
    )
}

/// What protection did of `report`: its pauses and stops.
fn answered(report: &Report) -> usize {
    report.pauses + report.protection.stops()
}

#[test]
fn an_overrun_the_running_work_frees_within_the_margin_rides_out_into_swap() {
    let balanced = replay(
        &overrun_of(&[14], Load::Balanced),
        HORIZON,
        Estimates::Recorded,
    );
    let light = replay(
        &overrun_of(&[14], Load::Light),
        HORIZON,
        Estimates::Recorded,
    );

    assert_eq!(answered(&balanced), 0, "{}", balanced.render());
    assert!(balanced.past_ram > 0, "{}", balanced.render());
    assert!(answered(&light) > 0, "{}", light.render());
}

#[test]
fn an_overrun_past_the_margin_s_time_is_paused_or_stopped() {
    let long = [14; 5];
    let balanced = replay(
        &overrun_of(&long, Load::Balanced),
        HORIZON,
        Estimates::Recorded,
    );
    let full = replay(&overrun_of(&long, Load::Full), HORIZON, Estimates::Recorded);

    assert!(answered(&balanced) > 0, "{}", balanced.render());
    assert_eq!(answered(&full), 0, "{}", full.render());
}

/// A build of 8 GiB for twenty minutes beside one that holds 4 GiB for six
/// and 14 for three more. Its end lies past the `balanced` margin's two
/// minutes, so the overrun does not ride out. Either stop loses six
/// minutes of work, while a pause of the first loses only the three it
/// waits for the second to end, and free swap takes its 8 GiB.
#[test]
fn an_overrun_pauses_the_run_whose_pause_loses_least_into_free_swap() {
    let builds = vec![
        build("a", 0, 8, minutes(20)),
        holding(
            &[4, 4, 4, 4, 4, 4, 14, 14, 14],
            build("b", 0, 4, minutes(1)),
        ),
    ];
    let recording = Recording {
        load: Load::Balanced,
        ..recording(16, builds)
    };

    let report = replay(&with_swap(20, 16, recording), HORIZON, Estimates::Recorded);

    assert_eq!(
        (report.pauses, report.protection.stops()),
        (1, 0),
        "{}",
        report.render()
    );
    assert_eq!(report.finished, 2, "{}", report.render());
}

/// The CI job of 8 GiB ends a minute into the build's overrun of five,
/// which its end alone frees within the `balanced` margin of two minutes.
#[test]
fn an_overrun_a_ci_job_s_end_frees_within_the_margin_rides_out_into_swap() {
    let ci_job = Arrival {
        runs_for: Some(minutes(2)),
        ..job("a", 0, 8)
    };
    let overrunning = holding(&[4, 14, 14, 14, 14, 14, 4], build("b", 0, 4, minutes(1)));
    let recording = Recording {
        load: Load::Balanced,
        ..recording(16, vec![ci_job, overrunning])
    };

    let report = replay(&with_swap(20, 16, recording), HORIZON, Estimates::Recorded);

    assert_eq!(answered(&report), 0, "{}", report.render());
    assert!(report.past_ram > 0, "{}", report.render());
}

/// Under `full`, the overrun begins with 2 GiB in swap and a margin of the
/// 14 GiB left free. Growing to 28 GiB fills 6 GiB more of swap, leaving 8,
/// while RAM runs 4 GiB past the plan. Counted in RAM and in swap alike,
/// the 8 GiB past RAM would run 12 GiB past the plan, beyond the margin.
#[test]
fn memory_growing_past_ram_counts_once_against_a_ride_out_s_margin() {
    let report = replay(
        &overrun_of(&[14, 20], Load::Full),
        HORIZON,
        Estimates::Recorded,
    );

    assert_eq!(answered(&report), 0, "{}", report.render());
    assert_eq!(report.oom_kills, 0, "{}", report.render());
}

#[test]
fn a_displaced_command_that_swap_cannot_hold_stops_rather_than_pauses() {
    let low = Arrival {
        tier: Tier::New,
        ..build("new", 0, 12, minutes(30))
    };
    let builds = vec![low, build("finishing", 60, 12, minutes(8))];
    let recording = with_swap(20, 4, recording(20, builds));

    let report = replay(&recording, HORIZON, Estimates::Recorded);

    assert_eq!((report.pauses, report.stops), (0, 1), "{}", report.render());
    assert_eq!(report.finished, 2, "{}", report.render());
}

#[test]
fn runs_that_demand_more_than_the_cores_each_slow_by_the_same_share() {
    let builds = vec![
        using(8, build("a", 0, 4, minutes(10))),
        using(8, build("b", 0, 4, minutes(10))),
    ];
    let alone = replayed_for(&on_cores(16, builds.clone()));
    let shared = replayed_for(&on_cores(8, builds));

    assert!(alone <= minutes(11), "{alone:?}");
    assert!((minutes(20)..=minutes(21)).contains(&shared), "{shared:?}");
}

#[test]
fn leaving_out_a_run_larger_than_the_machine_ends_its_repeats_and_keeps_the_rest() {
    let builds = vec![
        build("larger", 0, 21, minutes(10)),
        build("as large", 0, 20, minutes(10)),
    ];
    let mut recording = recording(20, builds);
    let repeating = replay(&recording, PAST_LIMITS, Estimates::Recorded);

    assert_eq!(recording.leave_out_larger(), 1);

    let report = replay(&recording, PAST_LIMITS, Estimates::Recorded);
    assert!(repeating.protection.stops() > 1, "{}", repeating.render());
    assert_eq!(report.protection.stops(), 0, "{}", report.render());
    assert_eq!(report.waits.by_kind[&WaitKind::Command].count, 1);
}

#[test]
fn an_agent_larger_than_the_machine_is_not_left_out() {
    let agent = Arrival {
        peak: 21 * GIB,
        ..launch("agent", 0)
    };
    let mut recording = recording(20, vec![agent]);

    assert_eq!(recording.leave_out_larger(), 0);
}

#[test]
fn the_report_gives_each_run_s_slowdown_the_cores_used_and_the_time_to_its_end() {
    let builds = vec![
        using(8, build("a", 0, 4, minutes(10))),
        using(8, build("b", 0, 4, minutes(10))),
        build("c", 0, 5, minutes(5)),
    ];

    let report = replay(&on_cores(8, builds), HORIZON, Estimates::Recorded);

    let slowdown = report.slowdown.overall.expect("runs with curves ended");
    // Each ran alone for the step before the other started.
    assert_eq!(slowdown.count, 2);
    assert!((1.95..=2.0).contains(&slowdown.max), "{}", report.render());
    assert_eq!(report.without_curve, 1);
    let used = report.usage.mean.overall.expect("work ran");
    assert!(used.cpu > 0.95, "{}", report.render());
    // 13 GiB of 20 for five minutes, then 8 GiB.
    assert!((0.45..0.48).contains(&used.memory), "{}", report.render());
    let completion = report.completion.by_kind[&WaitKind::Command];
    assert!(
        completion.max >= minutes(20).as_secs(),
        "{}",
        report.render()
    );
    assert_eq!(report.makespan, Some(completion.max));
    assert_eq!(report.usage.series.overall.len(), 21);
}

#[test]
fn a_run_without_a_curve_loads_nothing_and_keeps_its_recorded_duration() {
    let builds = vec![
        using(8, build("a", 0, 4, minutes(10))),
        build("b", 0, 4, minutes(30)),
    ];

    let replayed = replayed_for(&on_cores(8, builds));

    assert!(
        (minutes(30)..=minutes(31)).contains(&replayed),
        "{replayed:?}"
    );
}

#[test]
fn running_agents_load_the_cpu_and_slow_a_build_beside_them() {
    let mut arrivals: Vec<Arrival> = (0..4).map(|n| launch(&format!("agent {n}"), 0)).collect();
    arrivals.push(using(4, build("build", 120, 4, minutes(10))));

    let replayed = replayed_for(&on_cores(4, arrivals));

    // Four agents of a core each and a build of four share four cores.
    assert!(
        (minutes(21)..=minutes(23)).contains(&replayed),
        "{replayed:?}"
    );
}

#[test]
fn the_report_names_what_held_work_while_idle_cores_had_room() {
    let builds = vec![
        build("first", 0, 15, minutes(30)),
        build("second", 60, 15, minutes(30)),
    ];

    let report = replay(&recording(20, builds), HORIZON, Estimates::Recorded);

    let held = &report.held_beside_idle_cores;
    let memory = held.get(&WaitReason::Memory).copied().unwrap_or(0);
    assert!(memory >= minutes(28).as_secs(), "{}", report.render());
    let room = report.waited_with_room.overall.map(|room| room.cpu);
    assert_eq!(Some(held.values().sum()), room, "{}", report.render());
    let idle = report.cores_idle_beside_waits;
    assert!(idle.is_some_and(|idle| idle > 0.0), "{idle:?}");
}

#[test]
fn a_job_beside_a_running_job_waits_while_the_simulated_cpu_is_busy() {
    // The second arrives once the first has kept the cores busy for a CPU
    // window.
    let busy_job = |name: &str, seconds: i64| Arrival {
        runs_for: Some(minutes(10)),
        ..using(8, job(name, seconds, 2))
    };
    let recording = on_cores(8, vec![busy_job("a", 0), busy_job("b", 120)]);

    let report = replay(&recording, HORIZON, Estimates::Recorded);

    let jobs = report.waits.by_kind[&WaitKind::Job];
    assert!(jobs.max >= minutes(7).as_secs(), "{}", report.render());
    let held = report.waits.held.get(&WaitReason::Cpu);
    assert!(held.is_some_and(|held| *held > 0), "{}", report.render());
    // The waiting job had memory but no idle core.
    let room = report.waited_with_room.by_kind[&WaitKind::Job];
    assert!(room.memory >= minutes(7).as_secs(), "{}", report.render());
    assert_eq!(room.cpu, 0, "{}", report.render());
}

#[test]
fn a_cpu_needs_a_core_and_an_agent_estimate_within_its_cores() {
    let cpu = Cpu {
        cores: 4,
        agent_millicores: 500,
    };
    assert_eq!(Cpu::new(4, 0.5), Some(cpu));
    assert_eq!(Cpu::new(0, 0.0), None);
    assert_eq!(Cpu::new(2, 2.5), None);
    assert_eq!(Cpu::new(2, -0.5), None);
}

#[test]
fn recorded_waits_count_by_the_tier_their_rank_rose_from() {
    let wait = |entry: &str, base: Tier, queued: i64, holds: Vec<Hold>| QueueWait {
        entry: entry.to_owned().into(),
        kind: WaitKind::Command,
        repository: None,
        space: None,
        run: None,
        rank: Some(WaitRank {
            priority: Priority::NORMAL,
            tier: Tier::Finishing,
            base,
        }),
        light: false,
        memory: None,
        queued_at: at(queued),
        holds,
        pooled: false,
    };
    let memory = |seconds| Hold {
        reason: WaitReason::Memory,
        seconds,
    };
    let started = [
        Started {
            at: at(3600),
            wait: wait("aged", Tier::New, 0, vec![memory(3000)]),
        },
        Started {
            at: at(3600),
            wait: wait("built", Tier::Finishing, 3540, vec![memory(60)]),
        },
    ];

    let waits = Waits::recorded(&started);

    assert_eq!(waits.by_tier[&Tier::New].max, 3600);
    assert_eq!(waits.by_tier[&Tier::Finishing].max, 60);
    assert_eq!(waits.held[&WaitReason::Memory], 3060);
    let text = waits.render();
    assert!(text.contains("new") && text.contains("1h00m"), "{text}");
}

fn arrivals() -> impl Strategy<Value = Vec<Arrival>> {
    let kind = prop_oneof![
        Just(WaitKind::Launch),
        Just(WaitKind::Restore),
        Just(WaitKind::Job),
        Just(WaitKind::Review),
        Just(WaitKind::Command),
        Just(WaitKind::SeedBuild),
    ];
    let tier = prop_oneof![
        Just(Tier::New),
        Just(Tier::Started),
        Just(Tier::Finishing),
        Just(Tier::Checking),
        Just(Tier::Merging),
    ];
    let priority = prop_oneof![
        Just(Priority::LOW),
        Just(Priority::NORMAL),
        Just(Priority::URGENT)
    ];
    let arrival = (
        kind,
        tier,
        priority,
        (0..4u8, 0..3600i64),
        (0..16u64, 0..16u64),
        (1..30u64, any::<bool>(), proptest::option::of(0..16u32)),
    );
    let arrival = arrival.prop_map(
        |(kind, tier, priority, (space, at_), (estimate, peak), (runs_for, light, cores))| {
            let agent = matches!(kind, WaitKind::Launch | WaitKind::Restore);
            let run = matches!(
                kind,
                WaitKind::Job | WaitKind::Command | WaitKind::SeedBuild
            );
            Arrival {
                id: String::new().into(),
                kind,
                repository: None,
                space: Some(format!("space {space}").into()),
                priority,
                tier,
                at: at(at_),
                light: agent && light,
                run: None,
                estimate: Some(estimate * GIB),
                peak: peak * GIB,
                curve: cores
                    .filter(|_| run)
                    .map(|cores| RunCurve::steady(cores * 1000)),
                runs_for: (!agent).then(|| minutes(runs_for)),
                started_at: at(at_),
                pooled: false,
                follows: None,
                needs: Vec::new(),
                exclusive: Vec::new(),
            }
        },
    );
    proptest::collection::vec(arrival, 1..12).prop_map(|mut arrivals| {
        for (n, arrival) in arrivals.iter_mut().enumerate() {
            arrival.id = format!("entry {n}").into();
        }
        arrivals
    })
}

/// Runs of keys of one repository, each with earlier whole runs at one
/// size and later runs that may need more, but never more than 11 GiB,
/// among agents' launches; with what the earlier runs tell.
fn keyed() -> impl Strategy<Value = (HashMap<RepositoryId, RunHistory>, Vec<Arrival>)> {
    let key = (any::<bool>(), 1..8u64, 1..12u64, 2..6usize);
    let arrival = (0..4usize, 0..3600i64, 1..30u64, 0..2u8);
    let keys = proptest::collection::vec(key, 1..4);
    let arrivals = proptest::collection::vec(arrival, 1..10);
    (keys, arrivals).prop_map(|(keys, arrivals)| {
        let repository = RepositoryId::from("repo");
        let run_key = |index: usize, job: bool| match job {
            true => RunKey::CiJob {
                workflow: "ci.yml".into(),
                name: format!("key {index}"),
                labels: vec!["shoal".into()].into(),
            },
            false => RunKey::Command(CommandKey::Named(format!("key {index}"))),
        };
        let mut history = RunHistory::default();
        for (index, (job, gib, _, runs)) in keys.iter().enumerate() {
            for run in 0..*runs {
                history.record(&run_key(index, *job), &whole(run as i64, gib * GIB));
            }
        }
        let arrivals = (arrivals.into_iter().enumerate())
            .map(|(n, (index, seconds, runs_for, tier))| {
                let name = format!("entry {n}");
                let Some((job, gib, peak, _)) = keys.get(index) else {
                    return launch(&name, seconds);
                };
                let tier = [Tier::New, Tier::Finishing][usize::from(tier)];
                Arrival {
                    id: name.clone().into(),
                    kind: [WaitKind::Command, WaitKind::Job][usize::from(*job)],
                    tier,
                    run: Some(RunOf {
                        repository: repository.clone(),
                        key: run_key(index, *job),
                        arguments: None,
                    }),
                    estimate: Some(gib * GIB),
                    peak: peak * GIB,
                    runs_for: Some(minutes(runs_for)),
                    ..launch(&name, seconds)
                }
            })
            .collect();
        (HashMap::from([(repository, history)]), arrivals)
    })
}

/// A whole run that ended `seconds` before the replay, holding `peak`
/// bytes.
fn whole(seconds: i64, peak: u64) -> RunUsage {
    RunUsage {
        ended_at: at(-3600 + seconds),
        peak_memory: peak,
        duration: minutes(10),
        whole: true,
        oom_killed: false,
        estimate: None,
        pauses: Vec::new(),
        stop: None,
        curve: Default::default(),
        after_stop: false,
        failed: false,
        shortfall: None,
        request: None,
        lesson: None,
        arguments: None,
    }
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// With memory enough for everything, nothing waits for memory.
    #[test]
    fn with_ample_memory_nothing_waits_for_memory(arrivals in arrivals()) {
        let recording = recording(1 << 20, arrivals);

        let report = replay(&recording, HORIZON, Estimates::Recorded);

        prop_assert_eq!(report.waits.held.get(&WaitReason::Memory), None);
        prop_assert_eq!(report.idle_memory, 0);
        prop_assert_eq!(report.unstarted, 0);
    }

    /// Sharing the cores slows a run and never speeds it up.
    #[test]
    fn no_paced_run_takes_less_than_its_recorded_duration(
        arrivals in arrivals(),
        cores in 1..16u32,
        agent_millicores in 0..2000u32,
    ) {
        let recording = Recording {
            cpu: Cpu { cores, agent_millicores },
            ..recording(1 << 20, arrivals)
        };

        let report = replay(&recording, PAST_LIMITS, Estimates::Recorded);

        let fastest = report.slowdown.overall.map_or(1.0, |slowdown| slowdown.min);
        prop_assert!(fastest >= 1.0, "{}", report.render());
    }

    /// With memory for every peak at once, protection stops nothing,
    /// whichever estimates count the work.
    #[test]
    fn with_memory_for_every_peak_nothing_is_stopped(
        (history, arrivals) in keyed(),
        calibrated in any::<bool>(),
    ) {
        let peaks: u64 = arrivals.iter().map(|arrival| arrival.peak).sum();
        let recording = Recording {
            memory: Memory { work: peaks, critical: peaks, swap: None },
            cpu: AMPLE_CPU,
            load: Load::default(),
            arrivals,
            history,
            outside: Outside::default(),
            policy: Policy::default(),
            reaction: Reaction::default(),
        };
        let estimates = match calibrated {
            true => Estimates::Calibrated,
            false => Estimates::Recorded,
        };

        let report = replay(&recording, PAST_LIMITS, estimates);

        prop_assert_eq!(report.protection.stops(), 0, "{}", report.render());
    }

    /// With calibrated estimates, protection never stops work that passes
    /// its estimate twice at that estimate: its first stop raises it.
    #[test]
    fn calibrated_work_is_stopped_at_most_once_for_an_estimate_it_passes(
        (history, arrivals) in keyed(),
        gib in 12..40u64,
    ) {
        let recording = Recording {
            memory: memory(gib),
            cpu: AMPLE_CPU,
            load: Load::default(),
            arrivals,
            history,
            outside: Outside::default(),
            policy: Policy::default(),
            reaction: Reaction::default(),
        };

        let report = replay(&recording, PAST_LIMITS, Estimates::Calibrated);

        prop_assert_eq!(report.protection.repeated(), 0, "{}", report.render());
    }
}

/// Properties that replay twice per case past the limits.
fn twice_replayed() -> proptest::test_runner::Config {
    proptest::test_runner::Config {
        cases: 64,
        ..shoal_core::test_support::properties::config()
    }
}

proptest! {
    #![proptest_config(twice_replayed())]

    /// Cores enough for every demand slow nothing, so work other than CI
    /// jobs runs as it would without its curves, for its recorded
    /// durations. Admission reads the CPU only for a job beside others.
    #[test]
    fn cores_for_every_demand_change_no_wait_or_end(
        mut arrivals in arrivals(),
        gib in 8..40u64,
    ) {
        arrivals.retain(|arrival| arrival.kind != WaitKind::Job);
        let with = recording(gib, arrivals);
        let without = Recording {
            arrivals: (with.arrivals.iter().cloned())
                .map(|arrival| Arrival { curve: None, ..arrival })
                .collect(),
            ..with.clone()
        };

        let paced = replay(&with, PAST_LIMITS, Estimates::Recorded);
        let unpaced = replay(&without, PAST_LIMITS, Estimates::Recorded);

        prop_assert_eq!(&paced.waits, &unpaced.waits, "{}", paced.render());
        prop_assert_eq!(&paced.completion, &unpaced.completion, "{}", paced.render());
        prop_assert_eq!(paced.seconds, unpaced.seconds);
    }

    /// A replay depends on its recording alone.
    #[test]
    fn replaying_a_recording_twice_reports_the_same(
        arrivals in arrivals(),
        gib in 4..64u64,
    ) {
        let recording = recording(gib, arrivals);

        prop_assert_eq!(
            replay(&recording, PAST_LIMITS, Estimates::Recorded),
            replay(&recording, PAST_LIMITS, Estimates::Recorded)
        );
    }
}
