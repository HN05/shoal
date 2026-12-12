use rusqlite::Connection;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::pool::{PooledTask, PooledWork},
    launches::SpaceChoice,
    space_names::SpaceSelector,
    test_support::pooled_task,
};

use super::{
    claims,
    commands::{Command, tests::answer},
    decide::{self, Record},
    records::{claim, confirm, entries, granted, put, unrecorded},
};
use crate::{daemon::PooledStart, time::UnixTime};

fn database() -> Connection {
    crate::test_support::with_machines(&["laptop", "server", "desk"])
}

fn member(id: &str) -> MemberId {
    id.to_owned().into()
}

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn task() -> PooledTask {
    pooled_task("pooled", 7, "laptop", (None, 10))
}

fn hub() -> shoal_protocol::hub::Member {
    serde_json::from_value(serde_json::json!({
        "id": "desk", "number": 1, "kind": "machine", "name": "desk", "version": null,
        "joined_at": 1, "last_seen": null, "connected": true, "hub": true,
    }))
    .unwrap()
}

/// The caller pooled a start and went offline. Another machine claimed and
/// recorded it. The caller, back, finds no grant and no row of its own to
/// run.
#[test]
fn a_former_caller_has_nothing_of_the_start_to_run_again() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    let claimed = claim(&tx, &task().space, &member("server"), at(20)).unwrap();
    claims::claim(&tx, &claimed.unwrap().space, claims::Work::Start);
    confirm(&tx, &task().space, &member("server"), true).unwrap();
    assert!(
        entries(&tx.state()).is_empty(),
        "the claimer records it now"
    );
    assert!(granted(&tx.state(), &member("laptop")).is_empty());
}

/// A claimer crashed between the hub's grant and recording the space. On
/// restart it reads its grant, records the start and confirms it, which
/// drops the row; once it had recorded the space but not its launch, it
/// records it again.
#[test]
fn a_grant_a_crash_left_unrecorded_is_recorded_on_restart() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    claim(&tx, &task().space, &member("server"), at(20)).unwrap();
    // The crash: nothing recorded on the server.
    let grants = granted(&tx.state(), &member("server"));
    assert_eq!(
        grants.len(),
        1,
        "the hub keeps the grant until it is confirmed"
    );
    let claimed = claims::Step::Claimed;
    assert_eq!(decide::record(claimed, None), Record::Run);
    assert_eq!(
        decide::record(claimed, Some(PooledStart::Unqueued)),
        Record::Again
    );
    assert_eq!(
        decide::record(claimed, Some(PooledStart::Queued)),
        Record::Recorded
    );
    confirm(&tx, &task().space, &member("server"), true).unwrap();
    assert!(entries(&tx.state()).is_empty());
}

/// A rename while the start waits changes its only record, so the machine
/// that claims it records the space under the new name.
#[test]
fn a_rename_while_the_start_waits_reaches_its_claimer() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    let rename = Command::Rename("renamed".parse().unwrap());
    answer(&tx, &hub(), &task().space, rename).unwrap();
    let claimed = claim(&tx, &task().space, &member("server"), at(20)).unwrap();
    let PooledWork::Start { launch, .. } = claimed.unwrap().work else {
        panic!("the pooled task is a start");
    };
    assert_eq!(launch.name.unwrap().as_str(), "renamed");
}

/// A space whose claim may replace it refuses changes: one a crash cut off
/// before its launch was queued, which a recording run again replaces.
#[test]
fn a_space_is_unsettled_while_its_claim_may_remove_it() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    claims::claim(&tx, &task().space, claims::Work::Start);
    let steps = [
        (claims::Step::Claimed, true),
        (claims::Step::Recorded, false),
    ];
    for (step, unsettled) in steps {
        claims::set(&tx, &task().space, step);
        assert_eq!(
            super::claimed_space_unsettled(&tx.state(), &task().space),
            unsettled,
            "{step:?}"
        );
    }
}

/// A claimer reports the space it recorded before it confirms the grant.
/// From the report the space is the claimer's, so the hub answers for it,
/// lists it and routes past it no more, though it still holds the row.
#[test]
fn a_space_its_claimer_reported_is_the_claimer_s_before_it_confirms() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    claim(&tx, &task().space, &member("server"), at(20)).unwrap();
    assert_eq!(unrecorded(&tx.state()).len(), 1, "unreported, it is pooled");
    let reported = serde_json::json!({"name": "pooled", "status": "queued", "reported_at": 30});
    crate::test_support::record_listed_space(&tx, "server", ("pooled", 7), &reported).unwrap();
    assert!(unrecorded(&tx.state()).is_empty());
    assert_eq!(entries(&tx.state()).len(), 1, "the hub holds the row");
}

/// A pooled copy of the space `source`, which it names by ID.
fn copying(source: &str) -> PooledTask {
    let mut copying = task();
    if let PooledWork::Start { launch, .. } = &mut copying.work {
        let source = SpaceSelector::id(&source.to_owned().into());
        launch.copy = Some(SpaceChoice::Space(source));
    }
    copying
}

/// The hub offered a copy to the server, where its source ran, and the
/// source then moved to the desk: the claim goes to the desk alone.
#[test]
fn a_copy_is_granted_only_to_the_machine_that_runs_its_source_as_it_is_claimed() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &copying("source"), at(10)).unwrap();
    let reported = serde_json::json!({"name": "source", "status": "queued", "reported_at": 30});
    crate::test_support::record_listed_space(&tx, "desk", ("source", 3), &reported).unwrap();
    let space = &task().space;
    assert!(
        (claim(&tx, space, &member("server"), at(20)).unwrap()).is_none(),
        "the source runs on the desk"
    );
    assert!(
        (claim(&tx, space, &member("desk"), at(20)).unwrap()).is_some(),
        "the desk runs the source"
    );
}

/// The source's own grant was confirmed to the desk, which has not
/// reported it yet: neither the pool nor the directory lists it, but the
/// desk's claim of it does.
#[test]
fn a_copy_is_granted_to_the_machine_that_claimed_its_source_before_its_first_report() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &copying("source"), at(10)).unwrap();
    let source = "source".to_owned().into();
    crate::directory::claim_space(&tx, &member("desk"), &source).unwrap();
    let space = &task().space;
    assert!(
        (claim(&tx, space, &member("server"), at(20)).unwrap()).is_none(),
        "the desk claimed the source"
    );
    assert!(
        (claim(&tx, space, &member("desk"), at(20)).unwrap()).is_some(),
        "the desk claimed the source"
    );
}
