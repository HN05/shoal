use std::{collections::BTreeMap, path::PathBuf};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::handed_runs::{HandedRun, KeptRun, RunOutput, RunResult};
use shoal_protocol::processes::{Identity, UniqueId};
use shoal_protocol::runs::{CommandKey, Configured};

use super::{
    Delivery, Ended, RETAIN, StoredRun, cancelled_by_leaving, delivery, expired, missed,
    restores_stopped_agent,
};
use crate::time::UnixTime;

pub(crate) const STARTED: UnixTime = UnixTime::from_seconds(1_797_027_000);
pub(crate) const RESULT: RunResult = RunResult {
    code: 0,
    seconds: 143,
};

/// A run that has yet to end, which `specs/handed_runs.qnt`'s replay
/// starts from.
pub(crate) fn running() -> StoredRun {
    StoredRun {
        run_id: "run".into(),
        space_id: "space".into(),
        command: "test".into(),
        output: RunOutput {
            stdout: PathBuf::from("/tmp/space/shoal-runs/run.out"),
            stderr: PathBuf::from("/tmp/space/shoal-runs/run.err"),
        },
        token: "token".into(),
        runner: None,
        started_at: STARTED,
        kept: false,
        ended: None,
        handed: None,
        carried_in: None,
        carried: false,
    }
}

/// What a caller in the worktree `/w` handed: `cargo test` in `crates/a`,
/// with `PATH` as every process there gets it and `RUST_LOG` of its own.
pub(crate) fn handed() -> HandedRun {
    HandedRun {
        command: vec!["cargo".into(), "test".into()],
        key: CommandKey::Argv(vec!["cargo".into(), "test".into()]),
        configured: None,
        now: false,
        directory: None,
        working_directory: PathBuf::from("/w/crates/a"),
        env: BTreeMap::from([
            ("PATH".into(), "/usr/bin".into()),
            ("RUST_LOG".into(), "debug".into()),
            ("SHOAL_PORT_WEB".into(), "4100".into()),
        ]),
    }
}

/// `handed` as a package carries it, first arriving at [`STARTED`].
pub(crate) fn carried_run() -> KeptRun {
    KeptRun {
        command: vec!["cargo".into(), "test".into()],
        key: CommandKey::Argv(vec!["cargo".into(), "test".into()]),
        configured: None,
        now: false,
        directory: None,
        working_directory: PathBuf::from("crates/a"),
        env: BTreeMap::from([("RUST_LOG".into(), "debug".into())]),
        arrived_at: STARTED,
    }
}

/// Record a run of the space `space` whose runner has yet to report its end.
pub(crate) fn record_run(tx: &shoal_store::Write<'_>, space: &SpaceId) {
    let run = StoredRun {
        space_id: space.clone(),
        ..running()
    };
    super::insert(tx, run, STARTED);
}

/// Record a run of the space `space` that a stop of its agent kept.
pub(crate) fn record_kept_run(tx: &shoal_store::Write<'_>, space: &SpaceId) {
    let run = StoredRun {
        space_id: space.clone(),
        kept: true,
        ..running()
    };
    super::insert(tx, run, STARTED);
}

fn ended(at: UnixTime, delivery: Delivery) -> StoredRun {
    let ended = Some(Ended {
        result: Some(RESULT),
        at,
        delivery,
    });
    StoredRun { ended, ..running() }
}

/// Whether `run` ended without a result.
pub(crate) fn ended_lost(run: &StoredRun) -> bool {
    run.ended.is_some_and(|ended| ended.result.is_none())
}

/// Whether a stop kept `run`, and when and where its result went once it
/// ended.
pub(crate) fn observed(run: &StoredRun) -> (bool, Option<(Delivery, UnixTime)>) {
    let ended = run.ended.map(|ended| (ended.delivery, ended.at));
    (run.kept, ended)
}

pub(crate) fn hand_over_carries(run: &StoredRun) -> bool {
    run.carried
}

pub(super) fn samples() -> Vec<StoredRun> {
    let runner = |unique| Identity {
        pid: 4242,
        birth: "1797027000.123456".into(),
        unique,
    };
    let started = StoredRun {
        runner: Some(runner(None)),
        ..running()
    };
    let kept = StoredRun {
        kept: true,
        runner: Some(runner(Some(UniqueId {
            boot: "boot".into(),
            id: 99,
        }))),
        ..running()
    };
    let lost = StoredRun {
        ended: Some(Ended {
            result: None,
            ..ended(STARTED + RETAIN, Delivery::Update).ended.unwrap()
        }),
        ..running()
    };
    let handing = StoredRun {
        handed: Some(handed()),
        carried: true,
        ..running()
    };
    let carried_in = StoredRun {
        carried_in: Some(carried_run()),
        ..running()
    };
    // `shoal run test -- --nocapture` of a configured command, run now in a
    // directory of the worktree.
    let configured = |forwarded_arguments| Configured {
        definition: vec!["cargo".into(), "nextest".into(), "run".into()],
        forwarded_arguments,
    };
    let named = StoredRun {
        handed: Some(HandedRun {
            key: CommandKey::Named("test".into()),
            configured: Some(configured(true)),
            now: true,
            directory: Some(PathBuf::from("crates/a")),
            ..handed()
        }),
        ..running()
    };
    let named_carried_in = StoredRun {
        carried_in: Some(KeptRun {
            key: CommandKey::Named("test".into()),
            configured: Some(configured(false)),
            now: true,
            directory: Some(PathBuf::from("crates/a")),
            env: BTreeMap::new(),
            ..carried_run()
        }),
        ..running()
    };
    let samples = [
        running(),
        started,
        kept,
        ended(STARTED + RETAIN, Delivery::Follower),
        ended(STARTED + RETAIN, Delivery::Update),
        ended(STARTED + RETAIN, Delivery::Carried),
        handing,
        carried_in,
        named,
        named_carried_in,
        lost,
    ];
    // Each sample is a record of its own.
    (samples.into_iter().enumerate())
        .map(|(number, run)| StoredRun {
            run_id: format!("run-{number}").into(),
            ..run
        })
        .collect()
}

#[test]
fn a_followed_run_reaches_its_client_unless_a_stop_of_shoal_kept_it() {
    let run = running();
    assert_eq!(delivery(&run, true), Delivery::Follower);
    assert_eq!(delivery(&run, false), Delivery::Update);
    let kept = StoredRun { kept: true, ..run };
    assert_eq!(delivery(&kept, true), Delivery::Update);
}

#[test]
fn a_leaving_client_cancels_only_a_running_run_no_stop_kept() {
    assert!(cancelled_by_leaving(&running()));
    let kept = StoredRun {
        kept: true,
        ..running()
    };
    assert!(!cancelled_by_leaving(&kept));
    assert!(!cancelled_by_leaving(&ended(STARTED, Delivery::Follower)));
}

#[test]
fn only_a_kept_run_that_stays_and_has_not_ended_restores_a_stopped_agent() {
    assert!(!restores_stopped_agent(&running()));
    let kept = StoredRun {
        kept: true,
        ..running()
    };
    assert!(restores_stopped_agent(&kept));
    let ended = StoredRun {
        kept: true,
        ..ended(STARTED, Delivery::Update)
    };
    assert!(!restores_stopped_agent(&ended));
    let carried = StoredRun {
        carried: true,
        ..kept
    };
    assert!(!restores_stopped_agent(&carried));
}

#[test]
fn an_idle_agent_missed_only_a_result_its_client_received_after_its_turn() {
    let idle_since = STARTED + std::time::Duration::from_secs(60);
    let before = ended(STARTED, Delivery::Follower);
    let after = ended(idle_since, Delivery::Follower);
    assert!(!missed(&before, Some(idle_since)));
    assert!(missed(&after, Some(idle_since)));
    assert!(
        !missed(&after, None),
        "a working agent reads its client's result"
    );
    let sent = ended(idle_since, Delivery::Update);
    assert!(!missed(&sent, Some(idle_since)), "an update already went");
    assert!(!missed(&running(), Some(idle_since)));
}

#[test]
fn an_ended_run_expires_once_it_was_kept_long_enough() {
    let run = ended(STARTED, Delivery::Follower);
    assert!(!expired(
        &run,
        STARTED + RETAIN - std::time::Duration::from_secs(1)
    ));
    assert!(expired(&run, STARTED + RETAIN));
    assert!(!expired(&running(), STARTED + RETAIN * 2));
}
