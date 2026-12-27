use std::{path::Path, time::Duration};

use proptest::prelude::*;
use rusqlite::Connection;
use shoal_curves::Outlook;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{runs::CommandKey, test_support};
use shoal_store::test_support::seeds;

use super::*;
use crate::run_usage::{Asked, RunStop, expected_memory, forecast, record_run};
use crate::time::UnixTime;

const GIB: u64 = 1 << 30;

fn repository() -> RepositoryId {
    RepositoryId::from("repo")
}

fn argv(words: &str) -> RunKey {
    RunKey::Command(CommandKey::Argv(
        words.split(' ').map(str::to_owned).collect(),
    ))
}

/// The keys the runs are of, and those that have none, which borrow.
fn keys() -> Vec<RunKey> {
    let on = |name: &str, label: &str| RunKey::CiJob {
        workflow: "ci.yml".into(),
        name: name.into(),
        labels: vec![label.to_owned()].into(),
    };
    let job = |name: &str| on(name, "shoal");
    vec![
        job("rust"),
        on("rust", "docker"),
        job("lint"),
        RunKey::SeedBuild {
            cache: "target".into(),
        },
        RunKey::Command(CommandKey::Named("test".into())),
        argv("cargo nextest run -p a"),
        argv("cargo nextest run -p b"),
        argv("cargo build"),
        job("new"),
        on("rust", "new"),
        argv("cargo nextest run -p new"),
        argv("make"),
    ]
}

/// How a run ended, which decides what it tells.
#[derive(Debug, Clone, Copy)]
enum Ended {
    Whole,
    Protection,
    OomKilled,
    Cut,
}

/// A curve that holds `bytes` for three readings.
fn flat(bytes: u64) -> shoal_curves::Curve {
    let mut recording = shoal_curves::Recording::new(shoal_curves::READ_STEP);
    for reading in 1..=3 {
        recording.record(shoal_curves::Reading {
            at: shoal_curves::READ_STEP * reading,
            memory: bytes,
            cpu: None,
            concurrency: None,
            programs: Default::default(),
            fifo: shoal_curves::FifoUse::Unknown,
        });
    }
    recording.curve()
}

/// The run that ended at `ended_at` seconds, reaching `gib` GiB, as `ended`
/// says, admitted at `estimate` GiB, its prediction short by an eighth of
/// that where `gib` is even.
fn run(ended_at: i64, gib: u64, ended: Ended, estimate: Option<u64>) -> RunUsage {
    RunUsage {
        ended_at: UnixTime::from_seconds(1_000_000 + ended_at),
        peak_memory: gib * GIB / 4,
        duration: Duration::from_secs(60),
        whole: matches!(ended, Ended::Whole),
        oom_killed: matches!(ended, Ended::OomKilled),
        estimate: estimate.map(|estimate| estimate * GIB / 4),
        pauses: Vec::new(),
        stop: match ended {
            Ended::Protection => Some(RunStop::Protection),
            Ended::Cut => Some(RunStop::Other),
            Ended::Whole | Ended::OomKilled => None,
        },
        curve: flat(gib * GIB / 4),
        after_stop: false,
        failed: false,
        shortfall: gib.is_multiple_of(2).then_some(gib * GIB / 8),
        request: None,
        lesson: None,
        arguments: None,
    }
}

/// Runs of the first keys of [`keys`], each ending a minute after the one
/// before, so the store keeps every one, some of them reruns of a few
/// requests.
fn runs() -> impl Strategy<Value = Vec<(RunKey, RunUsage)>> {
    let ended = prop_oneof![
        6 => Just(Ended::Whole),
        2 => Just(Ended::Protection),
        1 => Just(Ended::OomKilled),
        1 => Just(Ended::Cut),
    ];
    let request = proptest::option::of(0..4u8);
    let generated = (
        0..8usize,
        0..64u64,
        ended,
        proptest::option::of(0..64u64),
        request,
    );
    proptest::collection::vec(generated, 0..60).prop_map(|runs| {
        (runs.into_iter().enumerate())
            .map(|(at, (key, gib, ended, estimate, request))| {
                let run = RunUsage {
                    request: request.map(|request| format!("request {request}").into()),
                    ..run(at as i64 * 60, gib, ended, estimate)
                };
                (keys()[key].clone(), run)
            })
            .collect()
    })
}

/// A store with one repository, `repo`.
fn database() -> Connection {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let kept = test_support::repository("repo", Path::new("/repo"));
    shoal_store::test_support::seeded(&mut db, |tx| seeds::repository(tx, &kept)).unwrap();
    db
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// The runs held in memory estimate every key, run or not, as the
    /// same runs in the store do.
    #[test]
    fn runs_in_memory_estimate_as_the_same_runs_stored(runs in runs()) {
        let mut db = database();
        let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
        let mut history = RunHistory::default();
        for (key, run) in &runs {
            record_run(db, &repository(), key, run);
            history.record(key, run);
        }

        for key in keys() {
            let stored = expected_memory(&db.state(), &repository(), &key, None);
            prop_assert_eq!(history.expected(&key, None), stored, "{:?}", key);
        }
    }

    /// The runs held in memory, as a replay holds them, forecast every key
    /// as the same runs in the store do.
    #[test]
    fn runs_in_memory_forecast_as_the_same_runs_stored(runs in runs()) {
        let mut db = database();
        let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
        let mut history = RunHistory::default();
        for (key, run) in &runs {
            record_run(db, &repository(), key, run);
            history.record(key, run);
        }

        let says = |forecast: Forecast| {
            let outlook = match forecast.outlook() {
                Outlook::Expected(expected) => {
                    Some((expected.demand(4), expected.end(4), expected.finish(4)))
                }
                Outlook::Unfamiliar => None,
            };
            (forecast.waiting_profile().cloned(), forecast.prediction(), outlook)
        };
        for key in keys() {
            let state = db.state();
            let stored = forecast(&state, &repository(), Asked::by_key(&key));
            prop_assert_eq!(says(history.forecast(Asked::by_key(&key))), says(stored), "{:?}", key);
        }
    }
}
