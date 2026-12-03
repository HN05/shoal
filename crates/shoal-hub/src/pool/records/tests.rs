use rusqlite::Connection;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::{
        pool::{PooledTask, PooledWork},
        routing::Vouched,
    },
    launches::Launch,
};
use shoal_schedule::placement::snapshot::{Lifetime, Request};

use super::{claim, entries, forget, oldest_first, put, unclaim, unpool, withdraw};
use crate::time::UnixTime;

fn database() -> Connection {
    crate::test_support::with_machines(&["desk", "laptop", "server"])
}

fn member(id: &str) -> MemberId {
    id.to_owned().into()
}

fn space() -> SpaceId {
    "pooled".to_owned().into()
}

fn task(pinned: Option<&str>) -> PooledTask {
    PooledTask {
        space: space(),
        number: 7.into(),
        name: "child".parse().unwrap(),
        request: Request {
            origin: Some("example.com/owner/repo".into()),
            base: None,
            agent: None,
            lifetime: Lifetime::Lasting,
            caller: member("laptop"),
            parent: None,
            skipped: Vec::new(),
            origin_elsewhere: false,
        },
        pinned: pinned.map(member),
        priority: None,
        queued_at: UnixTime::from_seconds(10),
        work: PooledWork::Start {
            launch: Box::new(Launch::default()),
            caller: Vouched::User,
        },
    }
}

fn claimed_by(db: &Connection) -> Option<MemberId> {
    let entries = entries(db).unwrap();
    entries[0].claim.as_ref().map(|claim| claim.machine.clone())
}

#[test]
fn one_machine_claims_a_task_and_another_finds_it_taken() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &member("laptop"),
        &task(None),
        UnixTime::from_seconds(20),
    )
    .unwrap();
    let now = UnixTime::from_seconds(30);
    let first = claim(&tx, &space(), &member("server"), now).unwrap();
    let (task, holder) = first.unwrap();
    assert_eq!((task.number, holder), (7.into(), member("laptop")));
    assert!(
        claim(&tx, &space(), &member("desk"), now)
            .unwrap()
            .is_none()
    );
    tx.commit().unwrap();
    assert_eq!(claimed_by(&db), Some(member("server")));
}

#[test]
fn only_the_pinned_machine_claims_a_pinned_task() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &member("laptop"),
        &task(Some("desk")),
        UnixTime::from_seconds(20),
    )
    .unwrap();
    let now = UnixTime::from_seconds(30);
    assert!(
        claim(&tx, &space(), &member("server"), now)
            .unwrap()
            .is_none()
    );
    assert!(
        claim(&tx, &space(), &member("desk"), now)
            .unwrap()
            .is_some()
    );
}

#[test]
fn an_unclaimed_task_returns_with_its_claimer_as_holder_and_keeps_its_pin() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &member("laptop"),
        &task(Some("desk")),
        UnixTime::from_seconds(20),
    )
    .unwrap();
    claim(&tx, &space(), &member("desk"), UnixTime::from_seconds(30)).unwrap();
    // Only its claimer unclaims it.
    unclaim(&tx, &space(), &member("laptop"), UnixTime::from_seconds(35)).unwrap();
    unclaim(&tx, &space(), &member("desk"), UnixTime::from_seconds(40)).unwrap();
    tx.commit().unwrap();
    let entry = entries(&db).unwrap().remove(0);
    assert!(entry.claim.is_none(), "{:?}", entry.claim);
    assert_eq!(entry.holder, member("desk"));
    assert_eq!(entry.pooled_at, UnixTime::from_seconds(40));
    assert_eq!(entry.task.pinned, Some(member("desk")));
}

#[test]
fn putting_a_claimed_task_again_keeps_its_claim() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &member("laptop"),
        &task(None),
        UnixTime::from_seconds(20),
    )
    .unwrap();
    claim(&tx, &space(), &member("server"), UnixTime::from_seconds(30)).unwrap();
    put(
        &tx,
        &member("laptop"),
        &task(None),
        UnixTime::from_seconds(40),
    )
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(claimed_by(&db), Some(member("server")));
}

#[test]
fn a_started_claim_stays_until_its_holder_takes_it_out() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &member("laptop"),
        &task(None),
        UnixTime::from_seconds(20),
    )
    .unwrap();
    claim(&tx, &space(), &member("server"), UnixTime::from_seconds(30)).unwrap();
    // The holder takes out no task another machine claims.
    unpool(&tx, &space(), &member("laptop")).unwrap();
    assert!(!entries(&tx).unwrap()[0].ended);
    // Its claimer started it, and the holder has yet to retire its record.
    unpool(&tx, &space(), &member("server")).unwrap();
    assert!(entries(&tx).unwrap()[0].ended);
    unpool(&tx, &space(), &member("laptop")).unwrap();
    assert!(entries(&tx).unwrap().is_empty());
}

#[test]
fn a_revoked_claimer_leaves_its_tasks_unclaimed() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &member("laptop"),
        &task(None),
        UnixTime::from_seconds(20),
    )
    .unwrap();
    claim(&tx, &space(), &member("server"), UnixTime::from_seconds(30)).unwrap();
    forget(&tx, &member("server")).unwrap();
    tx.commit().unwrap();
    assert_eq!(claimed_by(&db), None);
}

#[test]
fn only_the_holder_withdraws_a_task_another_machine_claimed() {
    let mut db = database();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let pooled_at = UnixTime::from_seconds(20);
    put(&tx, &member("laptop"), &task(None), pooled_at).unwrap();
    // Unclaimed, there is nothing to withdraw.
    withdraw(&tx, &space(), &member("laptop")).unwrap();
    assert!(!entries(&tx).unwrap()[0].withdrawn);
    claim(&tx, &space(), &member("server"), UnixTime::from_seconds(30)).unwrap();
    withdraw(&tx, &space(), &member("desk")).unwrap();
    assert!(!entries(&tx).unwrap()[0].withdrawn);
    withdraw(&tx, &space(), &member("laptop")).unwrap();
    assert!(entries(&tx).unwrap()[0].withdrawn);
}

#[test]
fn pooled_tasks_come_oldest_first_then_by_space() {
    let pooled = |at: i64, space: &str| {
        (
            UnixTime::from_seconds(at),
            SpaceId::from(space.to_owned()),
            space.to_owned(),
        )
    };
    let order = oldest_first(vec![pooled(5, "late"), pooled(3, "b"), pooled(3, "a")]);
    assert_eq!(order, ["a", "b", "late"]);
}
