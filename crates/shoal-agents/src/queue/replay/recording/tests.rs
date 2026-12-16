use super::*;
use crate::queue::waits::{QueueWait, WaitRank};
use shoal_daemon_base::run_usage::{RunKey, RunUsage};
use shoal_protocol::runs::CommandKey;

const GIB: u64 = 1 << 30;

const MEMORY: Memory = Memory {
    work: 32 * GIB,
    critical: 32 * GIB,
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
        },
    }
}

#[test]
fn a_command_runs_as_the_run_of_its_key_that_started_nearest_its_start() {
    let recorded = Recorded {
        waits: vec![started(WaitKind::Command, "work", 1000)],
        runs: vec![run(400, 60, 9), run(1010, 300, 5), run(5000, 60, 7)],
        agent_ends: Vec::new(),
        origins: Vec::new(),
        seed_requests: Vec::new(),
    };

    let (recording, left_out) = recording(recorded, MEMORY);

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
fn a_command_whose_run_the_store_lost_is_left_out() {
    let recorded = Recorded {
        waits: vec![started(WaitKind::Command, "work", 1000)],
        runs: vec![run(1000 + 31 * 60, 60, 9)],
        agent_ends: Vec::new(),
        origins: Vec::new(),
        seed_requests: Vec::new(),
    };

    let (recording, left_out) = recording(recorded, MEMORY);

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
        agent_ends: Vec::new(),
        origins: Vec::new(),
        seed_requests: Vec::new(),
    };

    let (recording, left_out) = recording(recorded, MEMORY);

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
        agent_ends: Vec::new(),
        origins: Vec::new(),
        seed_requests: Vec::new(),
    };

    let (recording, _) = recording(recorded, MEMORY);

    let history = &recording.history[&RepositoryId::from("repo")];
    let estimate = history
        .expected(&test_key())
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
        agent_ends: vec![
            ("work".into(), at(500)),
            ("work".into(), at(1600)),
            ("work".into(), at(2000)),
        ],
        origins: Vec::new(),
        seed_requests: Vec::new(),
    };

    let (recording, _) = recording(recorded, MEMORY);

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

    let (recording, _) = recording(recorded, MEMORY);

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
        agent_ends: Vec::new(),
        origins: vec![origin(400, 7), origin(1500, 8), origin(2900, 6)],
        seed_requests: Vec::new(),
    };

    let (recording, left_out) = recording(recorded, MEMORY);

    assert_eq!(left_out.lost, 1);
    assert_eq!(recording.outside.before, [origin(400, 7), origin(1500, 8)]);
    assert_eq!(recording.outside.growth, [(at(2900), 0)]);
}
