use rusqlite::Connection;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::pool::{PooledTask, PooledWork},
    test_support::pooled_task,
};

use super::{
    claims,
    commands::{Command, answer},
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
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    let claimed = claim(&tx, &task().space, &member("server"), at(20)).unwrap();
    claims::claim(&tx, &claimed.unwrap().space).unwrap();
    confirm(&tx, &task().space, &member("server"), true).unwrap();
    assert!(
        entries(&tx).unwrap().is_empty(),
        "the claimer records it now"
    );
    assert!(granted(&tx, &member("laptop")).unwrap().is_empty());
}

/// A claimer crashed between the hub's grant and recording the space. On
/// restart it reads its grant, records the start and confirms it, which
/// drops the row; once it had recorded the space but not its launch, it
/// records it again.
#[test]
fn a_grant_a_crash_left_unrecorded_is_recorded_on_restart() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    claim(&tx, &task().space, &member("server"), at(20)).unwrap();
    // The crash: nothing recorded on the server.
    let grants = granted(&tx, &member("server")).unwrap();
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
    assert!(entries(&tx).unwrap().is_empty());
}

/// A rename while the start waits changes its only record, so the machine
/// that claims it records the space under the new name.
#[test]
fn a_rename_while_the_start_waits_reaches_its_claimer() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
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
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    claims::claim(&tx, &task().space).unwrap();
    let steps = [
        (claims::Step::Claimed, true),
        (claims::Step::Recorded, false),
    ];
    for (step, unsettled) in steps {
        claims::set(&tx, &task().space, step).unwrap();
        assert_eq!(
            super::claimed_space_unsettled(&tx, &task().space).unwrap(),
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
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    claim(&tx, &task().space, &member("server"), at(20)).unwrap();
    assert_eq!(
        unrecorded(&tx).unwrap().len(),
        1,
        "unreported, it is pooled"
    );
    let reported = serde_json::json!({"name": "pooled", "status": "queued", "reported_at": 30});
    crate::test_support::record_listed_space(&tx, "server", ("pooled", 7), &reported).unwrap();
    assert!(unrecorded(&tx).unwrap().is_empty());
    assert_eq!(entries(&tx).unwrap().len(), 1, "the hub holds the row");
}

/// A connected `always_on` machine named `id` with room for heavy work in
/// the repository of `task()`.
fn serving(id: &str) -> shoal_protocol::hub::Member {
    use shoal_protocol::hub::availability::{Availability, AvailabilityReason, Classified};
    use shoal_schedule::placement::snapshot::{Capacity, Registered};
    shoal_protocol::hub::Member {
        connected: true,
        availability: Some(Classified {
            availability: Availability::AlwaysOn,
            reason: AvailabilityReason::Set,
        }),
        capacity: Some(Capacity {
            repositories: vec![Registered {
                origin: task().request.origin.unwrap(),
                ..Registered::default()
            }],
            heavy_free: 1,
            light_free: true,
            memory_free: Some(1 << 30),
            ..Capacity::default()
        }),
        ..shoal_protocol::hub::Member::unlisted(id.to_owned().into())
    }
}

/// The pooled CI job of `task()`'s space, waiting ungranted.
fn pooled_job() -> shoal_protocol::hub::pool::PoolEntry {
    let job = serde_json::from_value(serde_json::json!({
        "job": {"handle": "h1", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    let mut task = task();
    task.work = PooledWork::CiJob { job: Box::new(job) };
    shoal_protocol::hub::pool::PoolEntry {
        task,
        pooled_at: at(10),
        grant: None,
    }
}

#[test]
fn under_local_placement_every_machine_claims_a_job_at_once() {
    use shoal_schedule::placement::Policy;
    let members = [serving("desk"), serving("laptop")];
    let delays = |policy| {
        ["desk", "laptop"].map(|machine| {
            let claimable =
                super::claimable(vec![pooled_job()], (&members, policy), &member(machine));
            claimable[0].delay_seconds
        })
    };
    assert_eq!(delays(Policy::Local), [0, 0]);
    assert!(delays(Policy::Balanced).iter().any(|delay| *delay > 0));
}
