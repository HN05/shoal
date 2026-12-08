use super::*;
use crate::queue::waits::{QueueWait, WaitRank};
use shoal_daemon_base::run_usage::{RunKey, RunUsage};
use shoal_protocol::runs::CommandKey;

const GIB: u64 = 1 << 30;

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
                first: None,
            }),
            light: false,
            memory: Some(2 * GIB),
            queued_at: at(start - 100),
            holds: Vec::new(),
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
        },
    }
}

#[test]
fn a_command_runs_as_the_run_of_its_key_that_started_nearest_its_start() {
    let recorded = Recorded {
        waits: vec![started(WaitKind::Command, "work", 1000)],
        runs: vec![run(400, 60, 9), run(1010, 300, 5), run(5000, 60, 7)],
        agent_ends: Vec::new(),
    };

    let (recording, left_out) = recording(recorded, 32 * GIB);

    assert_eq!(left_out, 0);
    let arrival = &recording.arrivals[0];
    assert_eq!(
        (arrival.at, arrival.estimate, arrival.peak, arrival.runs_for),
        (at(900), 2 * GIB, 5 * GIB, Some(Duration::from_secs(300)))
    );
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
    };

    let (recording, left_out) = recording(recorded, 32 * GIB);

    assert!(recording.arrivals.is_empty());
    assert_eq!(left_out, 1);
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
    };

    let (recording, _) = recording(recorded, 32 * GIB);

    let ran: Vec<_> = (recording.arrivals.iter())
        .map(|arrival| (arrival.peak, arrival.runs_for))
        .collect();
    assert_eq!(
        ran,
        [(2 * GIB, Some(Duration::from_secs(600))), (2 * GIB, None)]
    );
}
