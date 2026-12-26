use std::{path::Path, time::Duration};

use rusqlite::Connection;
use shoal_protocol::test_support;
use shoal_store::test_support::seeds;

use super::*;
use crate::run_usage::{Curve, RunStop, RunUsage, expected_memory, record_run};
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

/// The job `rust` of `ci.yml`, carrying `lower_bound`.
fn job(lower_bound: Option<u64>) -> QueuedJob {
    let mut job: QueuedJob = serde_json::from_value(serde_json::json!({
        "job": {"handle": "h1", "id": 4, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    job.lower_bound = lower_bound;
    job
}

/// A whole run that ended at `ended_at` seconds, reaching `peak` bytes.
fn run(ended_at: i64, peak: u64) -> RunUsage {
    RunUsage {
        ended_at: UnixTime::from_seconds(ended_at),
        peak_memory: peak,
        duration: Duration::from_secs(600),
        whole: true,
        oom_killed: false,
        estimate: None,
        pauses: Vec::new(),
        stop: None,
        curve: Curve::default(),
        after_stop: false,
        failed: false,
        shortfall: None,
        request: None,
        lesson: None,
        arguments: None,
    }
}

/// A run that protection stopped at `ended_at` seconds, once it reached
/// `peak` bytes.
fn stopped(ended_at: i64, peak: u64) -> RunUsage {
    RunUsage {
        whole: false,
        stop: Some(RunStop::Protection),
        ..run(ended_at, peak)
    }
}

/// Keep `runs` of the job, the last one latest.
fn record(db: &shoal_store::Write<'_>, runs: impl IntoIterator<Item = RunUsage>) {
    for run in runs {
        record_run(db, &repository(), &RunKey::ci_job(&job(None)), &run);
    }
}

fn expected(db: &shoal_store::Write<'_>, lower_bound: Option<u64>) -> Option<Estimate> {
    expected_job_memory(&db.state(), &repository(), &job(lower_bound))
}

fn after_stop(db: &shoal_store::Write<'_>, lower_bound: Option<u64>, peak: u64) -> Option<u64> {
    lower_bound_after_stop(
        &db.state(),
        &repository(),
        &job(lower_bound),
        (peak, None, None),
    )
}

#[test]
fn a_lower_bound_counts_as_a_stop_here_at_it_would() {
    let (mut carried, mut stopped_here) = (database(), database());
    let carried =
        &shoal_store::test_support::write_with(&mut carried, crate::migrations::TESTED).unwrap();
    let stopped_here =
        &shoal_store::test_support::write_with(&mut stopped_here, crate::migrations::TESTED)
            .unwrap();
    record(carried, (0..4).map(|at| run(at, 8 * GIB)));
    record(stopped_here, (0..4).map(|at| run(at, 8 * GIB)));
    record(stopped_here, [stopped(5, 12 * GIB)]);

    let raised = expected(carried, Some(12 * GIB));

    let memory = raised.map(|estimate| estimate.memory);
    assert!(memory > Some(12 * GIB), "{raised:?}");
    assert_eq!(raised, expected(stopped_here, None));
}

#[test]
fn a_job_no_runs_here_estimate_counts_at_its_bound() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();

    let memory = expected(db, Some(12 * GIB)).map(|estimate| estimate.memory);

    assert_eq!(memory, Some(12 * GIB));
    assert_eq!(expected(db, None), None);
}

#[test]
fn a_job_its_own_stops_alone_bound_counts_at_the_higher_floor() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, [stopped(1, 16 * GIB)]);

    let memory = |bound| expected(db, Some(bound)).map(|estimate| estimate.memory);

    assert_eq!(memory(12 * GIB), Some(16 * GIB));
    assert_eq!(memory(20 * GIB), Some(20 * GIB));
    assert_eq!(expected(db, None), None);
}

#[test]
fn a_lower_bound_its_own_stops_pass_adds_nothing() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, (0..4).map(|at| run(at, 8 * GIB)));
    record(db, [stopped(5, 12 * GIB)]);

    let own = expected_memory(
        &db.state(),
        &repository(),
        &RunKey::ci_job(&job(None)),
        None,
    );

    assert_eq!(expected(db, Some(10 * GIB)), own);
    assert_eq!(expected(db, Some(12 * GIB)), own);
}

#[test]
fn a_stop_past_its_estimate_bounds_the_job_at_its_peak() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, (0..4).map(|at| run(at, 8 * GIB)));

    assert_eq!(after_stop(db, None, 12 * GIB), Some(12 * GIB));
}

/// An idle machine let the job use only what memory outside Shoal left,
/// so a stop past that, though within its estimate, says it needs more.
#[test]
fn a_stop_past_the_room_an_idle_machine_left_bounds_the_job_at_its_peak() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, (0..4).map(|at| run(at, 8 * GIB)));
    let job = job(None);
    let bound = |may_use| {
        lower_bound_after_stop(&db.state(), &repository(), &job, (7 * GIB, None, may_use))
    };

    assert_eq!(bound(None), None);
    assert_eq!(bound(Some(6 * GIB)), Some(7 * GIB));
}

#[test]
fn a_stop_within_its_estimate_bounds_the_job_by_nothing_new() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, (0..4).map(|at| run(at, 8 * GIB)));

    assert_eq!(after_stop(db, None, 4 * GIB), None);
    assert_eq!(
        after_stop(db, Some(12 * GIB), 4 * GIB),
        Some(12 * GIB),
        "the bound the job carries outlasts a stop that tells nothing"
    );
}

#[test]
fn a_stop_past_the_bound_the_job_carries_raises_it() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    record(db, (0..4).map(|at| run(at, 8 * GIB)));
    let admitted = expected(db, Some(12 * GIB)).map(|estimate| estimate.memory);
    let past = admitted.unwrap() + GIB;

    assert_eq!(after_stop(db, Some(12 * GIB), past), Some(past));
}

mod properties;

/// `run` with a curve of one read at `peak` that ran `jobs`.
fn at_jobs(run: RunUsage, jobs: u32) -> RunUsage {
    let mut recording = shoal_curves::Recording::new(shoal_curves::READ_STEP);
    recording.record(shoal_curves::Reading {
        at: Duration::ZERO,
        memory: run.peak_memory,
        cpu: None,
        concurrency: Some(jobs),
        programs: Default::default(),
        fifo: shoal_curves::FifoUse::Unknown,
    });
    RunUsage {
        curve: recording.curve(),
        ..run
    }
}

#[test]
fn a_carried_bound_holds_from_one_job_beside_a_higher_stop_at_more_jobs() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let one_job = (0..10).map(|at| at_jobs(run(at, 4 * GIB), 1));
    record(db, one_job.chain([at_jobs(stopped(10, 20 * GIB), 8)]));

    let jobs = expected_job_jobs(&db.state(), &repository(), &job(Some(12 * GIB)));

    let floors = jobs.model.expect("its runs at one job fit").floors;
    assert_eq!((floors.at(1), floors.at(8)), (12 * GIB, 20 * GIB));
}

#[test]
fn a_job_past_its_fitted_jobs_counts_at_no_more_than_its_central_estimate() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let one_job = (0..10).map(|at| at_jobs(run(at, 4 * GIB), 1));
    record(db, one_job.chain([at_jobs(run(10, 16 * GIB), 1)]));
    let central = expected(db, None).expect("its runs estimate it").central();
    let jobs = expected_job_jobs(&db.state(), &repository(), &job(None));
    let recorded = jobs.job_cost.expect("its runs ran known jobs").bytes;
    assert!(recorded > central, "{recorded} within {central}");
    let model = jobs.model.expect("its runs at one job fit");

    let admitted_at = |jobs| job_admitted_at(&db.state(), &repository(), &job(None), Some(jobs));

    let fitted = model.fitted_jobs;
    let past = admitted_at(fitted + 1).unwrap() - admitted_at(fitted).unwrap();
    assert_eq!(past, central + model.margin_per_job);
}
