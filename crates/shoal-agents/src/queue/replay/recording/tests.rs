use super::*;
use crate::queue::waits::{QueueWait, WaitRank};
use shoal_daemon_base::run_usage::{RunKey, RunUsage};
use shoal_protocol::runs::CommandKey;

const GIB: u64 = 1 << 30;

const MEMORY: Memory = Memory {
    work: 32 * GIB,
    critical: 32 * GIB,
    swap: None,
};

const CPU: Cpu = Cpu {
    cores: 8,
    agent_millicores: 250,
};

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(1_000_000 + seconds)
}

fn test_key() -> RunKey {
    RunKey::Command(CommandKey::Named("test".into()))
}

/// The wait of `kind` in `space` that started at `start`.
fn started(kind: WaitKind, space: &str, start: i64) -> Started {
    Started {
        at: at(start),
        wait: QueueWait {
            entry: format!("{space} {start}").into(),
            kind,
            repository: Some("repo".into()),
            space: Some(space.to_owned().into()),
            run: (kind == WaitKind::Command).then(test_key),
            rank: Some(WaitRank {
                priority: Priority::URGENT,
                tier: Tier::Finishing,
                base: Tier::Started,
            }),
            light: false,
            memory: Some(2 * GIB),
            queued_at: at(start - 100),
            holds: Vec::new(),
            pooled: false,
        },
    }
}

/// A run of `test` that started at `start` and ran `seconds`, peaking at
/// `gib` GiB.
fn run(start: i64, seconds: u64, gib: u64) -> RecordedRun {
    RecordedRun {
        repository: "repo".into(),
        key: test_key(),
        usage: RunUsage {
            ended_at: at(start) + Duration::from_secs(seconds),
            peak_memory: gib * GIB,
            duration: Duration::from_secs(seconds),
            whole: true,
            oom_killed: false,
            estimate: Some(2 * GIB),
            pauses: Vec::new(),
            stop: None,
            curve: Default::default(),
            after_stop: false,
            failed: false,
            shortfall: None,
            request: None,
            lesson: None,
            arguments: None,
        },
    }
}

#[test]
fn a_command_runs_as_the_run_of_its_key_that_started_nearest_its_start() {
    let recorded = Recorded {
        waits: vec![started(WaitKind::Command, "work", 1000)],
        runs: vec![run(400, 60, 9), run(1010, 300, 5), run(5000, 60, 7)],
        unwaited: Unwaited::default(),
        agent_ends: Vec::new(),
        origins: Vec::new(),
        seed_requests: Vec::new(),
    };

    let (recording, left_out) = recording(recorded, MEMORY, CPU);

    assert_eq!(left_out, LeftOut::default());
    let arrival = &recording.arrivals[0];
    assert_eq!(
        (arrival.at, arrival.estimate, arrival.peak, arrival.runs_for),
        (
            at(900),
            Some(2 * GIB),
            5 * GIB,
            Some(Duration::from_secs(300))
        )
    );
    let run = arrival.run.as_ref().map(|run| &run.key);
    assert_eq!(run, Some(&test_key()));
    assert_eq!(
        (arrival.priority, arrival.tier),
        (Priority::URGENT, Tier::Started)
    );
}

#[test]
fn a_run_carries_its_curve_s_cpu_into_its_arrival_and_the_recording_the_machine_s_cpu() {
    let mut curve = shoal_curves::Recording::new(shoal_curves::READ_STEP);
    curve.record(shoal_curves::Reading {
        at: shoal_curves::READ_STEP,
        memory: GIB,
        cpu: Some(shoal_curves::Cpu::Cores(3.0)),
        concurrency: None,
        programs: Default::default(),
        fifo: shoal_curves::FifoUse::Unknown,
    });
    let mut paced = run(1010, 300, 5);
    paced.usage.curve = curve.curve();
    let recorded = Recorded {
        waits: vec![started(WaitKind::Command, "work", 1000)],
        runs: vec![paced],
        ..Recorded::default()
    };

    let (recording, _) = recording(recorded, MEMORY, CPU);

    assert_eq!(recording.cpu, CPU);
    let cpu = recording.arrivals[0]
        .curve
        .as_ref()
        .and_then(RunCurve::mean_cpu);
    assert_eq!(cpu, Some(3000));
}

#[test]
fn a_command_whose_run_the_store_lost_is_left_out() {
    let recorded = Recorded {
        waits: vec![started(WaitKind::Command, "work", 1000)],
        runs: vec![run(1000 + 31 * 60, 60, 9)],
        unwaited: Unwaited::default(),
        agent_ends: Vec::new(),
        origins: Vec::new(),
        seed_requests: Vec::new(),
    };

    let (recording, left_out) = recording(recorded, MEMORY, CPU);

    assert!(recording.arrivals.is_empty());
    assert_eq!(
        left_out,
        LeftOut {
            lost: 1,
            stopped: 0
        }
    );
}

/// The replay makes its own stops, so an attempt Shoal stopped is left
/// to it, while a run the user stopped runs as recorded.
#[test]
fn a_command_whose_run_shoal_stopped_is_left_to_the_replay() {
    let stopped = |start, stop| RecordedRun {
        usage: RunUsage {
            whole: false,
            stop: Some(stop),
            ..run(start, 60, 9).usage
        },
        ..run(start, 60, 9)
    };
    let recorded = Recorded {
        waits: vec![
            started(WaitKind::Command, "protected", 1000),
            started(WaitKind::Command, "displaced", 5000),
            started(WaitKind::Command, "user", 9000),
        ],
        runs: vec![
            stopped(1000, RunStop::Protection),
            stopped(5000, RunStop::Displaced),
            stopped(9000, RunStop::Other),
        ],
        unwaited: Unwaited::default(),
        agent_ends: Vec::new(),
        origins: Vec::new(),
        seed_requests: Vec::new(),
    };

    let (recording, left_out) = recording(recorded, MEMORY, CPU);

    assert_eq!(
        left_out,
        LeftOut {
            lost: 0,
            stopped: 2
        }
    );
    let ran: Vec<_> = (recording.arrivals.iter())
        .map(|arrival| arrival.space.clone())
        .collect();
    assert_eq!(ran, [Some("user".into())]);
}

/// The runs that ended before the first arrival set the estimates the
/// replay starts from; later ones run as the waits they started after.
#[test]
fn runs_that_ended_before_the_first_arrival_tell_the_estimates() {
    let recorded = Recorded {
        waits: vec![started(WaitKind::Command, "work", 1000)],
        runs: vec![run(100, 60, 3), run(300, 60, 3), run(1010, 300, 5)],
        unwaited: Unwaited::default(),
        agent_ends: Vec::new(),
        origins: Vec::new(),
        seed_requests: Vec::new(),
    };

    let (recording, _) = recording(recorded, MEMORY, CPU);

    let history = &recording.history[&RepositoryId::from("repo")];
    let estimate = history
        .expected(&test_key(), None)
        .map(|estimate| estimate.memory);
    assert_eq!(estimate, Some(3 * GIB));
    assert_eq!(recording.arrivals[0].peak, 5 * GIB);
}

#[test]
fn an_agent_runs_until_the_first_stop_of_its_space_after_its_start() {
    let recorded = Recorded {
        waits: vec![
            started(WaitKind::Launch, "work", 1000),
            started(WaitKind::Restore, "idle", 1000),
        ],
        runs: Vec::new(),
        unwaited: Unwaited::default(),
        agent_ends: vec![
            ("work".into(), at(500)),
            ("work".into(), at(1600)),
            ("work".into(), at(2000)),
        ],
        origins: Vec::new(),
        seed_requests: Vec::new(),
    };

    let (recording, _) = recording(recorded, MEMORY, CPU);

    let ran: Vec<_> = (recording.arrivals.iter())
        .map(|arrival| (arrival.peak, arrival.runs_for))
        .collect();
    assert_eq!(
        ran,
        [(2 * GIB, Some(Duration::from_secs(600))), (2 * GIB, None)]
    );
}

#[test]
fn origins_ended_before_the_first_arrival_start_the_margin_and_later_ones_its_growth() {
    let origin = |seconds, outside| Origin {
        at: at(seconds),
        outside,
        highest: outside,
    };
    // The first arrival comes at 2000; the origin of 1500 ends after it.
    let recorded = Recorded {
        waits: vec![started(WaitKind::Command, "work", 2000)],
        runs: vec![run(2010, 300, 5)],
        unwaited: Unwaited::default(),
        agent_ends: Vec::new(),
        origins: vec![
            origin(2300, 9),
            origin(400, 7),
            origin(1500, 8),
            origin(2000, 6),
            origin(2600, 5),
        ],
        seed_requests: Vec::new(),
    };

    let (recording, _) = recording(recorded, MEMORY, CPU);

    assert_eq!(recording.outside.before, [origin(400, 7)]);
    let growth = |seconds, growth| (at(seconds), growth);
    assert_eq!(
        recording.outside.growth,
        [
            growth(1500, 0),
            growth(2000, 0),
            growth(2300, 1),
            growth(2600, 0)
        ]
    );
}

#[test]
fn origins_split_at_the_first_arrival_the_recording_keeps() {
    let origin = |seconds, outside| Origin {
        at: at(seconds),
        outside,
        highest: outside,
    };
    // The command queued at 900 lost its run, so the replay starts at 2900.
    let recorded = Recorded {
        waits: vec![
            started(WaitKind::Command, "lost", 1000),
            started(WaitKind::Command, "work", 3000),
        ],
        runs: vec![run(3010, 300, 5)],
        unwaited: Unwaited::default(),
        agent_ends: Vec::new(),
        origins: vec![origin(400, 7), origin(1500, 8), origin(2900, 6)],
        seed_requests: Vec::new(),
    };

    let (recording, left_out) = recording(recorded, MEMORY, CPU);

    assert_eq!(left_out.lost, 1);
    assert_eq!(recording.outside.before, [origin(400, 7), origin(1500, 8)]);
    assert_eq!(recording.outside.growth, [(at(2900), 0)]);
}

/// A run of `key` that started at `start` and ran a minute.
fn run_of(key: RunKey, start: i64) -> RecordedRun {
    RecordedRun {
        key,
        ..run(start, 60, 1)
    }
}

#[test]
fn runs_stand_in_for_the_waits_before_the_first_wait_the_store_keeps() {
    let job = RunKey::CiJob {
        workflow: "ci".into(),
        name: "rust".into(),
        labels: vec!["shoal".into()].into(),
    };
    let runs = [
        run_of(
            RunKey::SeedBuild {
                cache: "target".into(),
            },
            100,
        ),
        run(1000, 300, 5),
        run_of(job, 2000),
        run(5010, 300, 5),
    ];
    let waits = vec![started(WaitKind::Command, "work", 5000)];
    let agent_starts = [("early".into(), at(900)), ("late".into(), at(6000))];

    let starts = starts_since(waits, &runs, &agent_starts, at(500));

    let stand_ins: Vec<_> = (starts.unwaited.runs.iter())
        .map(|started| (started.wait.kind, started.wait.queued_at, started.at))
        .collect();
    assert_eq!(
        stand_ins,
        [
            (WaitKind::Command, at(1000), at(1000)),
            (WaitKind::Job, at(2000), at(2000))
        ]
    );
    assert_eq!(
        (starts.unwaited.agent_starts, starts.unwaited.until),
        (1, Some(at(5000)))
    );
    assert_eq!(starts.waits.len(), 1);
    assert_eq!(
        starts.seed_requests,
        [(RepositoryId::from("repo"), at(100))]
    );
}

#[test]
fn a_store_without_waits_replays_each_run_from_its_start_at_no_rank() {
    let protected = RecordedRun {
        usage: RunUsage {
            whole: false,
            stop: Some(RunStop::Protection),
            ..run(2000, 60, 9).usage
        },
        ..run(2000, 60, 9)
    };
    let runs = [run(1000, 300, 5), protected];
    let starts = starts_since(Vec::new(), &runs, &[], UnixTime::EPOCH);
    let recorded = Recorded {
        waits: starts.waits,
        unwaited: starts.unwaited,
        runs: runs.to_vec(),
        ..Recorded::default()
    };
    let without_waits = recorded.without_waits();

    let (recording, left_out) = recording(recorded, MEMORY, CPU);

    assert_eq!(
        without_waits,
        WithoutWaits {
            runs: 2,
            agent_starts: 0,
            until: None
        }
    );
    assert_eq!(left_out.stopped, 1);
    let arrival = &recording.arrivals[0];
    assert_eq!(
        (arrival.at, arrival.priority, arrival.tier, arrival.estimate),
        (at(1000), Priority::default(), Tier::New, Some(2 * GIB))
    );
    assert_eq!(
        (arrival.peak, arrival.runs_for),
        (5 * GIB, Some(Duration::from_secs(300)))
    );
}

#[test]
fn without_waits_renders_only_the_counts_it_has() {
    let rendered = |runs, agent_starts, until| {
        WithoutWaits {
            runs,
            agent_starts,
            until,
        }
        .render()
    };

    assert_eq!(rendered(0, 0, Some(at(0))), "");
    let runs_only = rendered(2, 0, None);
    assert!(
        runs_only.starts_with("Without recorded waits\n  2 runs arrive")
            && !runs_only.contains("agent starts"),
        "{runs_only}"
    );
    let agents_only = rendered(0, 3, Some(at(0)));
    assert!(
        agents_only.starts_with("Without recorded waits, before ")
            && agents_only.contains("\n  3 agent starts are left out")
            && !agents_only.contains("runs arrive"),
        "{agents_only}"
    );
}
