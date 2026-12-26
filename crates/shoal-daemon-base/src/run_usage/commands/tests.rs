use std::{path::Path, time::Duration};

use rusqlite::Connection;
use shoal_protocol::test_support;
use shoal_store::test_support::seeds;

use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::{CommandKey, Estimate, EstimateSource};

use crate::run_usage::{RunKey, RunUsage, expected_command_memory, record_run};
use crate::time::UnixTime;

const GIB: u64 = 1 << 30;

/// A store with one repository, `repo`.
fn database() -> Connection {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let repository = test_support::repository("repo", Path::new("/repo"));
    shoal_store::test_support::seeded(&mut db, |tx| seeds::repository(tx, &repository)).unwrap();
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
        curve: Default::default(),
        after_stop: false,
        failed: false,
        shortfall: None,
        request: None,
        lesson: None,
        arguments: None,
    };
    let key = RunKey::Command(command.clone());
    record_run(db, &repository(), &key, &run);
}

fn estimate(db: &shoal_store::Write<'_>, command: &CommandKey) -> Option<Estimate> {
    expected_command_memory(&db.state(), &repository(), command, None)
}

/// The central prediction of `command` and whose runs made it.
fn central(db: &shoal_store::Write<'_>, command: &CommandKey) -> Option<(u64, EstimateSource)> {
    estimate(db, command).map(|estimate| (estimate.central(), estimate.source))
}

/// Whose errors set the margin of `command`.
fn errors(db: &shoal_store::Write<'_>, command: &CommandKey) -> Option<EstimateSource> {
    let margin = estimate(db, command)?.margin?;
    Some(margin.errors)
}

#[test]
fn new_arguments_take_the_median_of_their_family_s_runs() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, &argv("cargo nextest run -E test(a)"), 1, 2 * GIB);
    record(db, &argv("cargo nextest run -E test(b)"), 2, 7 * GIB);
    record(db, &argv("cargo nextest run"), 3, 6 * GIB);
    // Another family's runs leave this family's median alone, and give
    // the repository an error.
    record(db, &argv("cargo clippy --all-targets"), 4, 20 * GIB);
    record(db, &argv("cargo clippy --all-targets"), 5, 20 * GIB);
    let new = argv("cargo nextest run -E test(c)");
    assert_eq!(central(db, &new), Some((6 * GIB, EstimateSource::Family)));
}

#[test]
fn arguments_with_whole_runs_keep_their_own_estimate() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let narrow = argv("cargo nextest run -E test(a)");
    record(db, &narrow, 1, GIB);
    record(db, &narrow, 2, GIB);
    record(db, &argv("cargo nextest run -E test(b)"), 3, 7 * GIB);
    record(db, &argv("cargo nextest run -E test(c)"), 4, 7 * GIB);
    assert_eq!(central(db, &narrow), Some((GIB, EstimateSource::Own)));
}

#[test]
fn a_new_family_takes_the_median_of_the_repository_s_command_predictions() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    assert_eq!(estimate(db, &argv("cargo build")), None);
    // Each command counts once, at its own prediction, however often it
    // ran.
    for ended_at in 1..=5 {
        record(db, &argv("cargo doc"), ended_at, GIB);
    }
    record(db, &argv("cargo nextest run"), 6, 4 * GIB);
    record(db, &CommandKey::Named("lint".into()), 7, 9 * GIB);
    let repository_median = Some((4 * GIB, EstimateSource::Repository));
    assert_eq!(central(db, &argv("cargo build")), repository_median);
    assert_eq!(
        central(db, &CommandKey::Named("test".into())),
        repository_median
    );
}

#[test]
fn arguments_with_few_errors_borrow_their_family_s() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    for ended_at in 0..12 {
        let filter = format!("cargo nextest run -E test(t{ended_at})");
        record(db, &argv(&filter), 2 * ended_at, 4 * GIB);
        record(db, &argv(&filter), 2 * ended_at + 1, 5 * GIB);
    }
    let few = argv("cargo nextest run -E test(t0)");
    assert_eq!(errors(db, &few), Some(EstimateSource::Family));
    // A key outside any family borrows the repository's errors.
    let named = CommandKey::Named("lint".into());
    record(db, &named, 30, GIB);
    record(db, &named, 31, GIB);
    assert_eq!(errors(db, &named), Some(EstimateSource::Repository));
}
