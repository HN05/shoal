use rusqlite::Connection;
use serde_json::json;
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::hub::{
    directory::RepositoryOrigin,
    pool::{JobReport, LocalJob, ReportedJob},
};

use super::{confirm, merge_report, records, unclaim};
use crate::{pool::records as pool, time::UnixTime};

fn database() -> Connection {
    crate::test_support::with_machines(&["desk", "laptop"])
}

fn member(id: &str) -> MemberId {
    id.to_owned().into()
}

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn job(handle: &str) -> ReportedJob {
    ReportedJob {
        job: serde_json::from_value(json!({
            "job": {"handle": handle, "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
            "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
        }))
        .unwrap(),
        local: None,
    }
}

/// A report polled at `polled_at` that lists `jobs`.
fn report(polled_at: i64, jobs: Vec<ReportedJob>) -> JobReport {
    JobReport {
        repository: RepositoryOrigin {
            origin: Some("forge.example/team/repo".into()),
            url: None,
            name: "repo".into(),
        },
        polled_at: at(polled_at),
        labels: vec!["shoal".into()],
        jobs,
    }
}

/// The handles of the pooled jobs, each with its space's number.
fn pooled(db: &Connection) -> Vec<(String, SpaceNumber)> {
    let entries = pool::entries(db).unwrap();
    let mut pooled: Vec<(String, SpaceNumber)> = (entries.iter())
        .filter_map(|entry| Some((entry.task.job()?.job.handle.clone(), entry.task.number)))
        .collect();
    pooled.sort();
    pooled
}

fn space_of(db: &Connection, handle: &str) -> SpaceId {
    let rows = records::of_origin(db, "forge.example/team/repo").unwrap();
    let row = rows.into_iter().find(|row| row.key.handle == handle);
    row.unwrap().space
}

#[test]
fn two_machines_reports_of_one_job_pool_it_once_with_one_number() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(10, vec![job("h1")]), at(11)).unwrap();
    merge_report(&tx, &member("laptop"), &report(12, vec![job("h1")]), at(13)).unwrap();
    let pooled = pooled(&tx);
    assert_eq!(pooled.len(), 1, "{pooled:?}");
    assert!(pooled[0].1.get() > 0, "{pooled:?}");
}

#[test]
fn a_report_polled_after_a_jobs_last_sighting_removes_it_with_its_space() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let both = vec![job("taken"), job("waiting")];
    merge_report(&tx, &member("desk"), &report(10, both), at(11)).unwrap();
    merge_report(
        &tx,
        &member("laptop"),
        &report(20, vec![job("waiting")]),
        at(21),
    )
    .unwrap();
    let handles: Vec<String> = pooled(&tx).into_iter().map(|(handle, _)| handle).collect();
    assert_eq!(handles, ["waiting"]);
}

#[test]
fn a_stale_report_neither_removes_a_job_nor_adds_back_a_removed_one() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(20, vec![job("h1")]), at(21)).unwrap();
    merge_report(&tx, &member("laptop"), &report(10, vec![]), at(22)).unwrap();
    assert_eq!(
        pooled(&tx).len(),
        1,
        "a report older than the sighting removes nothing"
    );

    merge_report(&tx, &member("laptop"), &report(30, vec![]), at(31)).unwrap();
    merge_report(&tx, &member("desk"), &report(25, vec![job("h1")]), at(32)).unwrap();
    assert!(
        pooled(&tx).is_empty(),
        "the pool remembers the job it removed"
    );
}

#[test]
fn a_recorded_claim_keeps_the_job_in_the_pool_while_the_forge_lists_it() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(10, vec![job("h1")]), at(11)).unwrap();
    let space = space_of(&tx, "h1");
    pool::claim(&tx, &space, &member("laptop"), at(12)).unwrap();
    let row = records::of_space(&tx, &space).unwrap().unwrap();
    confirm(&tx, row, &member("laptop"), true).unwrap();

    let row = records::of_space(&tx, &space).unwrap().unwrap();
    assert!(row.job.recorded);
    let grants = pool::granted(&tx, &member("laptop")).unwrap();
    assert_eq!(grants.len(), 1, "the grant stays the claimer's");
}

#[test]
fn an_unclaimed_job_waits_again_with_its_number() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(10, vec![job("h1")]), at(11)).unwrap();
    let space = space_of(&tx, "h1");
    let number = pooled(&tx)[0].1;
    pool::claim(&tx, &space, &member("laptop"), at(12)).unwrap();
    let row = records::of_space(&tx, &space).unwrap().unwrap();
    confirm(&tx, row, &member("laptop"), true).unwrap();

    unclaim(&tx, &member("laptop"), &space).unwrap();
    let entries = pool::entries(&tx).unwrap();
    assert!(entries[0].grant.is_none(), "{entries:?}");
    assert_eq!(entries[0].task.number, number);
    let row = records::of_space(&tx, &space).unwrap().unwrap();
    assert!(!row.job.recorded);
}

#[test]
fn only_its_claimer_gives_a_job_back() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(10, vec![job("h1")]), at(11)).unwrap();
    let space = space_of(&tx, "h1");
    pool::claim(&tx, &space, &member("laptop"), at(12)).unwrap();

    unclaim(&tx, &member("desk"), &space).unwrap();
    let entries = pool::entries(&tx).unwrap();
    assert_eq!(entries[0].grant.as_ref().unwrap().machine, member("laptop"));
}

#[test]
fn the_pool_takes_over_a_job_a_machine_queued_with_its_space_and_number() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let local = SpaceId::from("queued-here");
    let mut queued = job("h1");
    queued.local = Some(LocalJob {
        space: local.clone(),
        number: 42.into(),
        admitted: false,
    });
    let dropped = merge_report(&tx, &member("desk"), &report(10, vec![queued]), at(11)).unwrap();
    assert_eq!(
        dropped,
        std::slice::from_ref(&local),
        "the machine drops its own copy"
    );
    assert_eq!(space_of(&tx, "h1"), local);
    assert_eq!(pooled(&tx), [("h1".to_owned(), 42.into())]);
    let entries = pool::entries(&tx).unwrap();
    assert!(entries[0].grant.is_none(), "it waits for a claim");
}

#[test]
fn a_job_a_machine_admitted_itself_stays_its_claim() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let mut admitted = job("h1");
    admitted.local = Some(LocalJob {
        space: "started-here".into(),
        number: 42.into(),
        admitted: true,
    });
    merge_report(&tx, &member("desk"), &report(10, vec![admitted]), at(11)).unwrap();
    let entries = pool::entries(&tx).unwrap();
    assert_eq!(entries[0].grant.as_ref().unwrap().machine, member("desk"));
    let row = records::of_space(&tx, &"started-here".into())
        .unwrap()
        .unwrap();
    assert!(row.job.recorded);
}
