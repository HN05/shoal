use std::{path::Path, time::Duration};

use shoal_protocol::test_support;
use shoal_store::test_support::seeds;

use super::*;
use crate::{run_usage::RunUsage, run_usage::record_run, time::UnixTime};

const GIB: u64 = 1 << 30;

/// A store with one repository, `repo`.
fn database() -> Connection {
    let db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let repository = test_support::repository("repo", Path::new("/repo"));
    seeds::repository(&db, &repository).unwrap();
    db
}

fn repository() -> RepositoryId {
    RepositoryId::from("repo")
}

/// The command `shoal run -- <words>`.
fn argv(words: &str) -> CommandKey {
    CommandKey::Argv(words.split(' ').map(str::to_owned).collect())
}

/// Keep a whole run of `command` that reached `peak` bytes, ending at
/// `ended_at` seconds.
fn record(db: &shoal_store::Write<'_>, command: &CommandKey, ended_at: i64, peak: u64) {
    let run = RunUsage {
        ended_at: UnixTime::from_seconds(ended_at),
        peak_memory: peak,
        duration: Duration::from_secs(600),
        whole: true,
        oom_killed: false,
        estimate: None,
        pauses: Vec::new(),
        stop: None,
    };
    let key = RunKey::Command(command.clone());
    record_run(db, &repository(), &key, &run).unwrap();
}

fn estimate(db: &Connection, command: &CommandKey) -> Option<CommandEstimate> {
    expected_command_memory(db, &repository(), command).unwrap()
}

#[test]
fn new_arguments_take_the_median_of_their_family_s_runs() {
    let mut db = database();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    record(db, &argv("cargo nextest run -E test(a)"), 1, 2 * GIB);
    record(db, &argv("cargo nextest run -E test(b)"), 2, 7 * GIB);
    record(db, &argv("cargo nextest run"), 3, 6 * GIB);
    // Another family's runs leave this family's median alone.
    record(db, &argv("cargo clippy --all-targets"), 4, 20 * GIB);
    assert_eq!(
        estimate(db, &argv("cargo nextest run -E test(c)")),
        Some(CommandEstimate {
            memory: 6 * GIB,
            source: EstimateSource::Family,
        })
    );
}

#[test]
fn arguments_with_whole_runs_keep_their_own_estimate() {
    let mut db = database();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let narrow = argv("cargo nextest run -E test(a)");
    record(db, &narrow, 1, GIB);
    record(db, &argv("cargo nextest run -E test(b)"), 2, 7 * GIB);
    record(db, &argv("cargo nextest run -E test(c)"), 3, 7 * GIB);
    assert_eq!(
        estimate(db, &narrow),
        Some(CommandEstimate {
            memory: GIB,
            source: EstimateSource::Own,
        })
    );
}

#[test]
fn a_new_family_takes_the_median_of_the_repository_s_command_estimates() {
    let mut db = database();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    assert_eq!(estimate(db, &argv("cargo build")), None);
    // Each command counts once, at its own estimate, however often it ran.
    for ended_at in 1..=5 {
        record(db, &argv("cargo doc"), ended_at, GIB);
    }
    record(db, &argv("cargo nextest run"), 6, 4 * GIB);
    record(db, &CommandKey::Named("lint".into()), 7, 9 * GIB);
    let repository_median = Some(CommandEstimate {
        memory: 4 * GIB,
        source: EstimateSource::Repository,
    });
    assert_eq!(estimate(db, &argv("cargo build")), repository_median);
    assert_eq!(
        estimate(db, &CommandKey::Named("test".into())),
        repository_median
    );
}
