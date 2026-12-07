use rusqlite::{Connection, OptionalExtension as _};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{hub::pool::PooledTask, test_support::pooled_task};

use super::{
    Found, Put, change, claim, confirm, entries, forget, forget_receipt, granted, oldest_first,
    put, take,
};
use crate::time::UnixTime;

fn database() -> Connection {
    crate::test_support::with_machines(&["desk", "laptop", "server"])
}

fn member(id: &str) -> MemberId {
    id.to_owned().into()
}

fn task() -> PooledTask {
    pooled_task("pooled", 7, "laptop", (None, 10))
}

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn granted_to(db: &Connection) -> Option<MemberId> {
    let entries = entries(db).unwrap();
    entries[0].grant.as_ref().map(|grant| grant.machine.clone())
}

#[test]
fn one_machine_is_granted_a_task_and_another_finds_it_taken() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    let first = claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    assert_eq!(first.unwrap().number, 7);
    let second = claim(&tx, &task().space, &member("desk"), at(30)).unwrap();
    assert!(second.is_none(), "the task stays granted to the server");
    tx.commit().unwrap();
    assert_eq!(granted_to(&db), Some(member("server")));
}

#[test]
fn a_granted_task_comes_back_to_its_claimer_after_a_lost_answer() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    let again = claim(&tx, &task().space, &member("server"), at(40)).unwrap();
    assert!(
        again.is_some(),
        "a claimer that never heard the grant claims it again"
    );
    let grants = granted(&tx, &member("server")).unwrap();
    assert_eq!(grants[0].grant.as_ref().unwrap().at, at(30));
}

#[test]
fn a_confirmation_drops_the_task_only_for_its_claimer() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    confirm(&tx, &task().space, &member("desk"), true, at(40)).unwrap();
    assert_eq!(entries(&tx).unwrap().len(), 1);
    confirm(&tx, &task().space, &member("server"), true, at(40)).unwrap();
    assert!(entries(&tx).unwrap().is_empty());
}

#[test]
fn a_send_of_a_task_another_machine_was_granted_adds_nothing() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    let renamed = task().named("renamed".parse().unwrap());
    let other = put(&tx, &member("desk"), &renamed, at(40)).unwrap();
    assert_eq!(other, Put::Granted);
    assert_eq!(granted_to(&tx), Some(member("server")));
}

#[test]
fn a_change_or_removal_waits_while_a_machine_is_granted_the_task() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    let renamed = change(&tx, &task().space, |task| {
        Some(task.named("renamed".parse().unwrap()))
    });
    assert!(matches!(renamed.unwrap(), Found::Waiting(task) if task.name.as_str() == "renamed"));
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    let taken = take(&tx, &task().space).unwrap();
    assert!(matches!(taken, Found::Granted(machine) if machine == member("server")));
    forget(&tx, &member("server")).unwrap();
    let taken = take(&tx, &task().space).unwrap();
    assert!(
        matches!(taken, Found::Waiting(_)),
        "a machine that left holds no grant"
    );
    assert!(matches!(take(&tx, &task().space).unwrap(), Found::Absent));
}

#[test]
fn the_pool_lists_its_tasks_oldest_first() {
    let pooled = vec![
        (at(30), "b".to_owned().into(), "newer"),
        (at(10), "c".to_owned().into(), "older"),
        (at(10), "a".to_owned().into(), "older, first by ID"),
    ];
    assert_eq!(
        oldest_first(pooled),
        ["older, first by ID", "older", "newer"]
    );
}

#[test]
fn a_send_its_caller_retries_after_a_claim_adds_nothing() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    confirm(&tx, &task().space, &member("server"), true, at(40)).unwrap();
    let again = put(&tx, &member("laptop"), &task(), at(40)).unwrap();
    assert_eq!(again, Put::Repeated, "the server records the space now");
    assert!(entries(&tx).unwrap().is_empty());
}

#[test]
fn a_send_retried_after_a_cancel_stays_cancelled() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    take(&tx, &task().space).unwrap();
    let again = put(&tx, &member("laptop"), &task(), at(30)).unwrap();
    assert_eq!(again, Put::Repeated);
    assert!(entries(&tx).unwrap().is_empty(), "the cancel stands");
    forget_receipt(&tx, &task().space, &member("laptop")).unwrap();
    let after = put(&tx, &member("laptop"), &task(), at(40)).unwrap();
    assert_eq!(
        after,
        Put::Kept,
        "a receipt goes once its sender sends the task no more"
    );
}

#[test]
fn a_send_of_a_space_another_machine_records_adds_nothing() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("desk"), at(30)).unwrap();
    confirm(&tx, &task().space, &member("desk"), true, at(40)).unwrap();
    let late = put(&tx, &member("server"), &task(), at(40)).unwrap();
    assert_eq!(late, Put::Granted, "the desk keeps the space's number");
}

#[test]
fn a_refused_start_leaves_no_number_kept_for_its_claimer() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    confirm(&tx, &task().space, &member("server"), false, at(40)).unwrap();
    assert!(entries(&tx).unwrap().is_empty());
    let kept = crate::directory::recorded_elsewhere(&tx, &member("desk"), &task().space).unwrap();
    assert!(!kept, "no number stays kept for a space nobody records");
}

#[test]
fn a_grant_hands_the_space_to_its_claimer_and_a_refusal_takes_it_back() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let claimer = |tx: &rusqlite::Connection| -> Option<String> {
        tx.query_row(
            "SELECT member_id FROM hub_space_claims WHERE space_id=?1",
            [&task().space],
            |row| row.get(0),
        )
        .optional()
        .unwrap()
    };
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    assert_eq!(
        claimer(&tx).as_deref(),
        Some("server"),
        "the directory follows the claimer before its first report"
    );
    confirm(&tx, &task().space, &member("server"), false, at(40)).unwrap();
    assert_eq!(claimer(&tx), None, "a refused start claims nothing");
}

/// A pooled start of `space`, numbered `number`, that works the issue
/// `#12`, below `parent` where one is given, claiming the issue as `claim`.
fn working(
    space: &str,
    number: u32,
    parent: Option<&str>,
    claim: shoal_protocol::links::issue::Claim,
) -> PooledTask {
    let mut task = pooled_task(space, number, "laptop", (None, 10));
    task.issues = vec!["https://forge.example/team/repo/issues/12".parse().unwrap()];
    task.parent = parent.map(|parent| parent.to_owned().into());
    let shoal_protocol::hub::pool::PooledWork::Start { launch, .. } = &mut task.work else {
        panic!("the pooled task is a start");
    };
    launch.claim = claim;
    task
}

/// The pool decides a race between two sole claims of one issue, as a
/// machine's link does: the second is refused, naming the first.
#[test]
fn a_second_sole_claim_of_a_pooled_issue_is_refused() {
    use shoal_protocol::links::issue::Claim;
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &member("laptop"),
        &working("first", 7, None, Claim::Sole),
        at(10),
    )
    .unwrap();
    let second = put(
        &tx,
        &member("desk"),
        &working("second", 8, None, Claim::Sole),
        at(20),
    );
    let refused = format!("{:#}", second.unwrap_err());
    assert!(refused.contains("pooled space 7"), "{refused}");
    let child = working("child", 10, Some("first"), Claim::Sole);
    assert_eq!(
        put(&tx, &member("desk"), &child, at(30)).unwrap(),
        Put::Kept,
        "a space below the worker takes the issue on"
    );
    let shared = put(
        &tx,
        &member("desk"),
        &working("shared", 9, None, Claim::Shared),
        at(40),
    );
    assert_eq!(shared.unwrap(), Put::Kept, "a shared claim goes beside it");
}

/// The line above a pooled start runs through the spaces machines record
/// too: pooled A, recorded B below it, and a new pooled C below B take one
/// issue on together.
#[test]
fn a_sole_claim_below_a_recorded_space_of_the_worker_s_line_is_kept() {
    use shoal_protocol::links::issue::Claim;
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &member("laptop"),
        &working("first", 7, None, Claim::Sole),
        at(10),
    )
    .unwrap();
    let recorded = serde_json::json!({
        "name": "recorded", "parent": "first", "status": "working", "reported_at": 0,
    });
    crate::test_support::record_listed_space(&tx, "server", ("recorded", 8), &recorded).unwrap();
    let below = working("below", 9, Some("recorded"), Claim::Sole);
    assert_eq!(
        put(&tx, &member("desk"), &below, at(20)).unwrap(),
        Put::Kept
    );
}
