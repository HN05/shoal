//! One job may do its full work on some labels and next to none on others.
use super::*;

/// Enough runs to fill every median, margin and model of a key.
const MANY: i64 = 40;

fn full() -> RunKey {
    job_on("rust", &["shoal", "linux"])
}

fn tiny() -> RunKey {
    job_on("rust", &["docker"])
}

fn keep(db: &shoal_store::Write<'_>, key: &RunKey, run: RunUsage) {
    record_run(db, &repository(), key, &run);
}

fn expected(db: &shoal_store::Write<'_>, key: &RunKey) -> Option<Estimate> {
    expected_memory(&db.state(), &repository(), key, None)
}

fn jobs(db: &shoal_store::Write<'_>, key: &RunKey) -> Jobs {
    expected_jobs(&db.state(), &repository(), key, None)
}

/// The run at `at` of a full build, whose peaks vary.
fn full_run(at: i64) -> RunUsage {
    let peak = if at % 2 == 0 { 20 } else { 22 };
    at_jobs(run(at, peak * GIB), 4)
}

#[test]
fn tiny_runs_on_other_labels_leave_a_full_job_s_estimate_and_margin() {
    let (mut alone, mut mixed) = (database(), database());
    let alone =
        &shoal_store::test_support::write_with(&mut alone, crate::migrations::TESTED).unwrap();
    let mixed =
        &shoal_store::test_support::write_with(&mut mixed, crate::migrations::TESTED).unwrap();
    for at in 0..MANY {
        keep(alone, &full(), full_run(at));
        keep(mixed, &full(), full_run(at));
        for _ in 0..3 {
            keep(mixed, &tiny(), at_jobs(run(at, 1 << 20), 1));
        }
    }

    let estimate = expected(mixed, &full()).unwrap();

    assert_eq!(Some(estimate), expected(alone, &full()));
    assert_eq!(estimate.central(), 21 * GIB);
    assert!(estimate.margin.is_some_and(|margin| margin.memory > 0));
    assert_eq!(jobs(mixed, &full()), jobs(alone, &full()));
    assert!(expected(mixed, &tiny()).unwrap().memory < GIB);
}

#[test]
fn labels_in_another_order_or_repeated_share_a_history() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    keep(db, &job_on("rust", &["shoal", "linux"]), run(1, 8 * GIB));
    keep(db, &job_on("rust", &["linux", "shoal"]), run(2, 8 * GIB));
    keep(
        db,
        &job_on("rust", &["shoal", "linux", "shoal"]),
        run(3, 8 * GIB),
    );

    let one_history = db.state().all::<RunsKind>().count();

    assert_eq!((one_history, kept_runs(db)), (1, 3));
    assert_eq!(
        expected(db, &job_on("rust", &["shoal"])),
        None,
        "fewer labels the same runner takes are another set"
    );
}

/// With two runs of its own, the full job has too few errors for a margin.
#[test]
fn sparse_history_borrows_no_error_from_the_job_s_other_labels() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    for at in 0..4 {
        keep(db, &full(), at_jobs(run(at, 8 * GIB), 4));
    }
    let before = (expected(db, &full()), jobs(db, &full()));
    let varying = |at: i64| at_jobs(run(10 + at, if at % 2 == 0 { GIB } else { 9 * GIB }), 4);
    for at in 0..MANY {
        keep(db, &tiny(), varying(at));
    }

    assert_eq!((expected(db, &full()), jobs(db, &full())), before);

    for at in 0..MANY {
        keep(db, &job("docs"), varying(at));
    }
    let margin = expected(db, &full()).and_then(|estimate| estimate.margin);
    let borrowed = margin.expect("an unrelated job's errors count");
    assert_eq!(borrowed.errors, EstimateSource::Repository);
    assert!(borrowed.memory > 0, "{borrowed:?}");
    let model = jobs(db, &full()).model.expect("its runs fit");
    assert_eq!(model.errors, EstimateSource::Repository);
    assert!(model.margin_per_job > 0, "{model:?}");
}

#[test]
fn a_job_without_eligible_errors_stays_unknown() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    keep(db, &full(), run(0, 8 * GIB));
    for at in 1..MANY {
        keep(db, &tiny(), run(at, GIB));
    }
    assert_eq!(expected(db, &full()), None);

    keep(db, &seed_build(), run(MANY, GIB));
    keep(db, &seed_build(), run(MANY + 1, GIB));
    let memory = expected(db, &full()).map(|estimate| estimate.memory);
    assert_eq!(memory, Some(8 * GIB));
}

#[test]
fn a_job_cost_comes_from_no_other_labels_of_the_job() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    keep(db, &full(), run(1, 8 * GIB));
    keep(db, &tiny(), at_jobs(run(2, 4 * GIB), 1));
    assert_eq!(jobs(db, &full()).job_cost, None);

    keep(db, &job("docs"), at_jobs(run(3, 2 * GIB), 1));

    let cost = jobs(db, &full()).job_cost;
    let expected = RecordedJobCost {
        bytes: 2 * GIB,
        source: EstimateSource::Repository,
    };
    assert_eq!(cost, Some(expected));
}

#[test]
fn a_stop_raises_its_own_labels_alone_and_no_other_labels_clear_it() {
    let mut db = database();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    for at in 0..4 {
        keep(db, &full(), at_jobs(run(at, 8 * GIB), 4));
        keep(db, &tiny(), at_jobs(run(at, GIB), 4));
    }
    let tiny_before = (expected(db, &tiny()), jobs(db, &tiny()));

    keep(db, &full(), at_jobs(stopped(10, 12 * GIB), 4));

    assert_eq!((expected(db, &tiny()), jobs(db, &tiny())), tiny_before);
    let raised = (expected(db, &full()), jobs(db, &full()));
    assert!(raised.0.is_some_and(|raised| raised.memory > 12 * GIB));
    keep(db, &tiny(), at_jobs(run(11, GIB), 8));
    assert_eq!((expected(db, &full()), jobs(db, &full())), raised);
}

/// The kept runs of an earlier release name no labels, so they could be
/// any label set's.
#[tokio::test]
async fn an_upgrade_keeps_other_runs_and_each_label_set_learns_anew() {
    let sample = include_str!("../../../tests/fixtures/records/run_usage.kind.sql");
    let (at_floor, _) = sample.split_once("-- At ").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite");
    shoal_store::test_support::schemas::samples::floor_store(
        &crate::migrations::SCHEMA,
        at_floor,
        &path,
    )
    .unwrap();

    let store = shoal_store::test_support::unsynced_store_with(path, crate::migrations::TESTED)
        .await
        .unwrap();

    let kinds: Vec<RunKind> = (store.state().all::<RunsKind>())
        .map(|kept| kept.kind)
        .collect();
    assert!(!kinds.contains(&RunKind::CiJob), "{kinds:?}");
    assert!(kinds.contains(&RunKind::Command), "{kinds:?}");
    let estimates = store
        .write(|tx| {
            seeds::repository(tx, &test_support::repository("repo", Path::new("/repo")))?;
            let before = expected(tx, &full());
            for at in [10, 11] {
                keep(tx, &full(), run(at, 8 * GIB));
                keep(tx, &tiny(), run(at, GIB));
            }
            Ok([before, expected(tx, &full()), expected(tx, &tiny())])
        })
        .await
        .unwrap();
    assert_eq!(
        estimates.map(|estimate| estimate.map(|estimate| estimate.central())),
        [None, Some(8 * GIB), Some(GIB)]
    );
}
