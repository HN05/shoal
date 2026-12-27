use rusqlite::Connection;
use serde_json::json;
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::hub::{
    directory::RepositoryOrigin,
    numbering::Revision,
    pool::{JobLowerBound, JobReport, LocalJob, ReportedJob},
};
use shoal_protocol::model::RunnerLabels;
use shoal_protocol::repository::OriginKey;
use shoal_store::Write;

use super::{bounds, confirm, merge_report, records, unclaim};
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

fn report(after: u64, jobs: Vec<ReportedJob>) -> JobReport {
    JobReport {
        repository: RepositoryOrigin {
            origin: Some(OriginKey::of("forge.example/team/repo")),
            url: None,
            name: "repo".into(),
        },
        polled_after: (after > 0).then(|| Revision::new(after)),
        labels: RunnerLabels {
            names: vec!["shoal".into()],
            workspace_containers: false,
        },
        listed: (jobs.iter())
            .map(|reported| reported.job.job.handle.clone())
            .collect(),
        jobs,
        claimed: Vec::new(),
    }
}

fn pooled(tx: &Write<'_>) -> Vec<(String, SpaceNumber)> {
    let entries = pool::entries(&tx.state());
    let mut pooled: Vec<(String, SpaceNumber)> = (entries.iter())
        .filter_map(|entry| Some((entry.task.job()?.job.handle.clone(), entry.task.number)))
        .collect();
    pooled.sort();
    pooled
}

fn space_of(tx: &Write<'_>, handle: &str) -> SpaceId {
    let rows = records::of_origin(&tx.state(), &OriginKey::of("forge.example/team/repo"));
    let row = rows.into_iter().find(|row| row.key.handle == handle);
    row.unwrap().space
}

#[test]
fn two_machines_reports_of_one_job_pool_it_once_with_one_number() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(0, vec![job("h1")]), at(11)).unwrap();
    merge_report(&tx, &member("laptop"), &report(0, vec![job("h1")]), at(13)).unwrap();
    let pooled = pooled(&tx);
    assert_eq!(pooled.len(), 1, "{pooled:?}");
    assert!(pooled[0].1.get() > 0, "{pooled:?}");
}

#[test]
fn a_report_polled_after_a_jobs_last_sighting_removes_it_with_its_space() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let both = vec![job("taken"), job("waiting")];
    merge_report(&tx, &member("desk"), &report(0, both), at(11)).unwrap();
    merge_report(
        &tx,
        &member("laptop"),
        &report(2, vec![job("waiting")]),
        at(51),
    )
    .unwrap();
    let handles: Vec<String> = pooled(&tx).into_iter().map(|(handle, _)| handle).collect();
    assert_eq!(handles, ["waiting"]);
}

#[test]
fn a_stale_report_neither_removes_a_job_nor_adds_back_a_removed_one() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(0, vec![job("h1")]), at(21)).unwrap();
    merge_report(&tx, &member("laptop"), &report(1, vec![]), at(22)).unwrap();
    assert_eq!(
        pooled(&tx).len(),
        1,
        "a report polled before it heard of a later revision removes nothing"
    );

    merge_report(&tx, &member("laptop"), &report(2, vec![]), at(61)).unwrap();
    merge_report(&tx, &member("desk"), &report(1, vec![job("h1")]), at(62)).unwrap();
    assert!(
        pooled(&tx).is_empty(),
        "the pool remembers the job it removed"
    );
}

#[test]
fn a_recorded_claim_keeps_the_job_in_the_pool_while_the_forge_lists_it() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(0, vec![job("h1")]), at(11)).unwrap();
    let space = space_of(&tx, "h1");
    pool::claim(&tx, &space, &member("laptop"), at(12)).unwrap();
    let row = records::of_space(&tx.state(), &space).unwrap();
    confirm(&tx, row, &member("laptop"), true).unwrap();

    let row = records::of_space(&tx.state(), &space).unwrap();
    assert!(row.job.recorded_in.is_some(), "{row:?}");
    let grants = pool::granted(&tx.state(), &member("laptop"));
    assert_eq!(grants.len(), 1, "the grant stays the claimer's");
}

#[test]
fn an_unclaimed_job_waits_again_with_its_number() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(0, vec![job("h1")]), at(11)).unwrap();
    let space = space_of(&tx, "h1");
    let number = pooled(&tx)[0].1;
    pool::claim(&tx, &space, &member("laptop"), at(12)).unwrap();
    let row = records::of_space(&tx.state(), &space).unwrap();
    confirm(&tx, row, &member("laptop"), true).unwrap();

    unclaim(&tx, &member("laptop"), &space).unwrap();
    let entries = pool::entries(&tx.state());
    assert!(entries[0].grant.is_none(), "{entries:?}");
    assert_eq!(entries[0].task.number, number);
    let row = records::of_space(&tx.state(), &space).unwrap();
    assert_eq!(row.job.recorded_in, None);
}

#[test]
fn a_job_given_back_keeps_its_number_for_its_claimer_no_more() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(0, vec![job("h1")]), at(11)).unwrap();
    let space = space_of(&tx, "h1");
    pool::claim(&tx, &space, &member("laptop"), at(12)).unwrap();
    let row = records::of_space(&tx.state(), &space).unwrap();
    confirm(&tx, row, &member("laptop"), true).unwrap();
    let kept_for_laptop =
        || crate::directory::recorded_elsewhere(&tx.state(), &member("desk"), &space);
    assert!(kept_for_laptop(), "the confirmation keeps it");

    unclaim(&tx, &member("laptop"), &space).unwrap();
    assert!(!kept_for_laptop());
}

#[test]
fn only_its_claimer_gives_a_job_back() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(0, vec![job("h1")]), at(11)).unwrap();
    let space = space_of(&tx, "h1");
    pool::claim(&tx, &space, &member("laptop"), at(12)).unwrap();

    unclaim(&tx, &member("desk"), &space).unwrap();
    let entries = pool::entries(&tx.state());
    assert_eq!(entries[0].grant.as_ref().unwrap().machine, member("laptop"));
}

fn queued_here(handle: &str, space: &str) -> ReportedJob {
    let mut queued = job(handle);
    queued.local = Some(LocalJob {
        space: space.into(),
        number: 42.into(),
        admitted: false,
    });
    queued
}

#[test]
fn the_pool_keeps_a_job_a_machine_queued_as_its_claim_with_its_space_and_number() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let report = report(0, vec![queued_here("h1", "queued-here")]);
    let dropped = (merge_report(&tx, &member("desk"), &report, at(11)).unwrap()).dropped;
    assert!(dropped.is_empty(), "{dropped:?}");
    assert_eq!(space_of(&tx, "h1"), SpaceId::from("queued-here"));
    assert_eq!(pooled(&tx), [("h1".to_owned(), 42.into())]);
    let entries = pool::entries(&tx.state());
    let grant = entries[0]
        .grant
        .as_ref()
        .expect("no other machine claims it");
    assert_eq!(grant.machine, member("desk"));
}

#[test]
fn a_machines_own_copy_takes_over_a_pooled_job_no_machine_claims() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("laptop"), &report(0, vec![job("h1")]), at(11)).unwrap();
    let report = report(0, vec![queued_here("h1", "queued-here")]);
    merge_report(&tx, &member("desk"), &report, at(13)).unwrap();
    assert_eq!(pooled(&tx), [("h1".to_owned(), 42.into())]);
    let entries = pool::entries(&tx.state());
    assert_eq!(entries[0].grant.as_ref().unwrap().machine, member("desk"));
}

#[test]
fn a_machine_drops_its_copy_of_a_job_another_machine_claimed() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("laptop"), &report(0, vec![job("h1")]), at(11)).unwrap();
    pool::claim(&tx, &space_of(&tx, "h1"), &member("laptop"), at(12)).unwrap();
    let report = report(0, vec![queued_here("h1", "queued-here")]);
    let dropped = (merge_report(&tx, &member("desk"), &report, at(14)).unwrap()).dropped;
    assert_eq!(dropped, [SpaceId::from("queued-here")]);
    let entries = pool::entries(&tx.state());
    assert_eq!(entries[0].grant.as_ref().unwrap().machine, member("laptop"));
}

#[test]
fn a_job_a_machine_admitted_itself_stays_its_claim() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let mut admitted = job("h1");
    admitted.local = Some(LocalJob {
        space: "started-here".into(),
        number: 42.into(),
        admitted: true,
    });
    merge_report(&tx, &member("desk"), &report(0, vec![admitted]), at(11)).unwrap();
    let entries = pool::entries(&tx.state());
    assert_eq!(entries[0].grant.as_ref().unwrap().machine, member("desk"));
    let row = records::of_space(&tx.state(), &"started-here".into()).unwrap();
    assert!(row.job.recorded_in.is_some(), "{row:?}");
}

#[test]
fn a_grant_a_lost_reply_left_waits_again_once_its_machine_holds_it_no_more() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let queued = report(0, vec![queued_here("h1", "queued-here")]);
    merge_report(&tx, &member("desk"), &queued, at(11)).unwrap();

    merge_report(&tx, &member("desk"), &report(2, vec![job("h1")]), at(51)).unwrap();
    let entries = pool::entries(&tx.state());
    assert!(entries[0].grant.is_none(), "{entries:?}");
    assert_eq!(pooled(&tx), [("h1".to_owned(), 42.into())]);
    let row = records::of_space(&tx.state(), &"queued-here".into()).unwrap();
    assert_eq!(
        row.job.recorded_in, None,
        "a machine that claims it records it anew"
    );
}

fn linked_job(handle: &str, spaces: &[&str]) -> ReportedJob {
    let mut linked = job(handle);
    linked.job.space_ids = spaces.iter().map(|space| (*space).into()).collect();
    linked
}

fn run_spaces(tx: &Write<'_>, space: &SpaceId) -> Vec<SpaceId> {
    let entries = pool::entries(&tx.state());
    let entry = entries
        .iter()
        .find(|entry| &entry.task.space == space)
        .unwrap();
    entry.task.job().unwrap().space_ids.clone()
}

#[test]
fn a_job_given_back_takes_the_run_links_reports_changed_while_it_was_granted() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let report_of = |after: u64, spaces: &[&str]| report(after, vec![linked_job("h1", spaces)]);
    merge_report(&tx, &member("laptop"), &report_of(1, &["work"]), at(11)).unwrap();
    let space = space_of(&tx, "h1");
    pool::claim(&tx, &space, &member("desk"), at(12)).unwrap();

    merge_report(&tx, &member("laptop"), &report_of(2, &[]), at(21)).unwrap();
    assert_eq!(run_spaces(&tx, &space), [SpaceId::from("work")], "granted");
    unclaim(&tx, &member("desk"), &space).unwrap();
    assert!(
        run_spaces(&tx, &space).is_empty(),
        "the space unlinked the run"
    );
}

#[test]
fn a_revoked_claimers_job_waits_again_with_the_run_links_reports_changed() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let report_of = |after: u64, spaces: &[&str]| report(after, vec![linked_job("h1", spaces)]);
    merge_report(&tx, &member("laptop"), &report_of(1, &["work"]), at(11)).unwrap();
    let space = space_of(&tx, "h1");
    pool::claim(&tx, &space, &member("desk"), at(12)).unwrap();
    let row = records::of_space(&tx.state(), &space).unwrap();
    confirm(&tx, row, &member("desk"), true).unwrap();
    merge_report(&tx, &member("laptop"), &report_of(2, &[]), at(21)).unwrap();

    pool::forget(&tx, &member("desk")).unwrap();
    let entries = pool::entries(&tx.state());
    assert!(entries[0].grant.is_none(), "{entries:?}");
    assert!(
        run_spaces(&tx, &space).is_empty(),
        "the space unlinked the run"
    );
    let row = records::of_space(&tx.state(), &space).unwrap();
    assert_eq!(row.job.recorded_in, None);
}

#[test]
fn a_member_that_left_links_no_run_to_a_pooled_job() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let report_of = |after: u64, spaces: &[&str]| report(after, vec![linked_job("h1", spaces)]);
    merge_report(&tx, &member("laptop"), &report_of(1, &["work"]), at(11)).unwrap();
    merge_report(&tx, &member("desk"), &report_of(1, &["there"]), at(12)).unwrap();
    let space = space_of(&tx, "h1");

    pool::forget(&tx, &member("laptop")).unwrap();
    assert_eq!(run_spaces(&tx, &space), [SpaceId::from("there")]);
    let row = records::of_space(&tx.state(), &space).unwrap();
    assert!(!row.job.links.contains_key(&member("laptop")), "{row:?}");
}

#[test]
fn a_report_forgets_a_pooled_job_whose_task_another_release_wrote() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(0, vec![job("h1")]), at(11)).unwrap();
    let space = space_of(&tx, "h1");
    crate::pool::records::keep_as_release(&tx, &space, "0.1.0");

    merge_report(&tx, &member("desk"), &report(0, vec![job("h1")]), at(21)).unwrap();
    let rows = records::all(&tx.state());
    assert_eq!(rows.len(), 1, "the job is pooled once, anew");
    assert_ne!(rows[0].space, space);
}

#[test]
fn a_late_report_removes_no_job_seen_in_a_revision_its_machine_had_not_heard_of() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(0, vec![job("h1")]), at(161)).unwrap();
    merge_report(&tx, &member("laptop"), &report(0, vec![]), at(100)).unwrap();
    assert_eq!(pooled(&tx).len(), 1, "an older omission removes nothing");
}

#[tokio::test]
async fn a_job_report_goes_to_no_hub_but_the_one_its_member_joined() {
    let root = tempfile::tempdir().unwrap();
    let machine = crate::stand_in::hub(&root, Default::default()).await;
    let reached = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reaching = reached.clone();
    let _link = crate::test_support::join_stand_in(&machine, "laptop", move |_| {
        reaching.store(true, std::sync::atomic::Ordering::SeqCst);
        shoal_protocol::hub::link::Reply::Delivered
    })
    .await;
    let daemon = crate::stand_in::StandIn::default();
    let desk = member("desk");
    let sent = machine.send_job_report(&daemon, &desk, report(1000, vec![]));
    assert!(sent.await.is_err());
    assert!(!reached.load(std::sync::atomic::Ordering::SeqCst));
}

const GIB: u64 = 1 << 30;

fn bound(name: &str, bytes: u64) -> JobLowerBound {
    JobLowerBound {
        run: "https://forge.example/team/repo/actions/runs/1"
            .parse()
            .unwrap(),
        name: name.to_owned(),
        labels: vec!["shoal".to_owned()].into(),
        bytes,
    }
}

fn on(labels: &[&str], bytes: u64) -> JobLowerBound {
    JobLowerBound {
        labels: labels.iter().map(|label| (*label).to_owned()).collect(),
        ..bound("rust", bytes)
    }
}

fn lower_bound(tx: &Write<'_>, handle: &str) -> Option<u64> {
    let entries = pool::entries(&tx.state());
    let job =
        (entries.iter()).find_map(|entry| entry.task.job().filter(|job| job.job.handle == handle));
    job.unwrap().lower_bound
}

#[test]
fn a_rerun_of_a_stopped_job_takes_the_lower_bound_its_stop_set() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    bounds::keep(&tx, &bound("rust", 12 * GIB), at(10));

    merge_report(&tx, &member("desk"), &report(0, vec![job("rerun")]), at(11)).unwrap();

    assert_eq!(lower_bound(&tx, "rerun"), Some(12 * GIB));
}

#[test]
fn a_stops_bound_reaches_no_other_job_of_its_run() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    bounds::keep(&tx, &bound("docs", 12 * GIB), at(10));

    merge_report(&tx, &member("desk"), &report(0, vec![job("rerun")]), at(11)).unwrap();

    assert_eq!(lower_bound(&tx, "rerun"), None);
}

#[test]
fn a_later_stop_of_a_job_only_raises_its_bound() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    bounds::keep(&tx, &bound("rust", 12 * GIB), at(10));
    bounds::keep(&tx, &bound("rust", 16 * GIB), at(11));
    bounds::keep(&tx, &bound("rust", 8 * GIB), at(12));

    merge_report(&tx, &member("desk"), &report(0, vec![job("rerun")]), at(13)).unwrap();

    assert_eq!(lower_bound(&tx, "rerun"), Some(16 * GIB));
}

#[test]
fn a_job_pooled_before_its_stop_takes_the_bound_from_the_next_report() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    merge_report(&tx, &member("desk"), &report(0, vec![job("rerun")]), at(11)).unwrap();
    bounds::keep(&tx, &bound("rust", 12 * GIB), at(12));

    merge_report(
        &tx,
        &member("laptop"),
        &report(1, vec![job("rerun")]),
        at(13),
    )
    .unwrap();

    assert_eq!(lower_bound(&tx, "rerun"), Some(12 * GIB));
}

#[test]
fn the_hub_forgets_a_bound_after_a_day() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    bounds::keep(&tx, &bound("rust", 12 * GIB), at(10));

    let day_later = at(10 + 24 * 60 * 60);
    merge_report(
        &tx,
        &member("desk"),
        &report(0, vec![job("rerun")]),
        day_later,
    )
    .unwrap();

    assert_eq!(lower_bound(&tx, "rerun"), None);
}

#[test]
fn a_rerun_another_machine_reports_takes_the_bound_of_its_labels_alone() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let rerun = |handle: &str, labels: &[&str]| {
        let mut rerun = job(handle);
        rerun.job.job.labels = labels.iter().map(|label| (*label).to_owned()).collect();
        rerun
    };
    bounds::keep(&tx, &on(&["shoal", "linux"], 12 * GIB), at(10));
    bounds::keep(&tx, &on(&["docker"], GIB), at(11));
    bounds::keep(&tx, &on(&["linux", "shoal"], 8 * GIB), at(12));

    let reruns = vec![
        rerun("full", &["linux", "shoal"]),
        rerun("tiny", &["docker"]),
        rerun("other", &["shoal"]),
    ];
    merge_report(&tx, &member("laptop"), &report(0, reruns), at(13)).unwrap();

    assert_eq!(lower_bound(&tx, "full"), Some(12 * GIB));
    assert_eq!(lower_bound(&tx, "tiny"), Some(GIB));
    assert_eq!(lower_bound(&tx, "other"), None);
}

#[test]
fn a_later_stop_on_other_labels_leaves_a_bound_to_expire_on_its_own() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    bounds::keep(&tx, &bound("rust", 12 * GIB), at(10));
    bounds::keep(&tx, &on(&["docker"], GIB), at(20));

    let day_later = at(15 + 24 * 60 * 60);
    let reruns = report(0, vec![job("rerun")]);
    merge_report(&tx, &member("laptop"), &reruns, day_later).unwrap();

    assert_eq!(lower_bound(&tx, "rerun"), None);
}
