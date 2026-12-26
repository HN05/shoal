use std::collections::BTreeMap;

use shoal_protocol::subscriptions::{
    catch_up::{Delivery, Reach},
    cursors::LogId,
};

use super::*;
use crate::{
    others::tests::{HUB_KEY, cursor},
    replica::tests::{laptop, repository, snapshot},
    test_support::{save_membership, write},
};

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

/// A session over an open link that lists the laptop, with its replica.
fn listed(reach: Reach) -> (Session, Replica) {
    let (mut session, mut replica) = (Session::default(), Replica::default());
    let _ = session.opened();
    let listing = BTreeMap::from([(Some(laptop()), reach)]);
    let _ = session.listed(listing, &mut replica);
    (session, replica)
}

fn migrated() -> rusqlite::Connection {
    shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap()
}

/// Take `delivery` into `session` and write what it changes at `now`.
fn step(
    tx: &Write<'_>,
    (session, replica): (&mut Session, &mut Replica),
    delivery: Delivery,
    now: UnixTime,
) -> Writes {
    let outcome = session.delivered(delivery, replica);
    let writes = || Writes::of(&tx.state(), session, &outcome.changes, now).unwrap();
    let written = writes();
    writes().write(tx);
    written
}

#[test]
fn a_delivery_writes_only_the_records_it_changes_with_their_cursor() {
    let mut db = migrated();
    let tx = write(&mut db).unwrap();
    let log = LogId::generate();
    let (mut session, mut replica) = listed(Reach::Online);
    let members = vec![repository("app", "app"), repository("tool", "tool")];
    step(
        &tx,
        (&mut session, &mut replica),
        snapshot(&log, 1, members),
        at(10),
    );
    let renamed = Delivery::Batch {
        after: cursor(&log, 1).sequence,
        cursor: cursor(&log, 2),
        changes: vec![
            Change::Put(Box::new(repository("app", "app"))),
            Change::Put(Box::new(repository("tool", "renamed"))),
        ],
    };

    let written = step(&tx, (&mut session, &mut replica), renamed, at(20));

    let put: Vec<&str> = written
        .put
        .iter()
        .map(|record| record.id.as_str())
        .collect();
    assert_eq!((put, written.removed), (vec!["tool"], Vec::new()));
    let (held, _, unread) = restore(&tx.state());
    let held_to = Held {
        cursor: cursor(&log, 2),
        last_current: at(20),
    };
    assert_eq!((held, unread), (vec![held_to], Vec::new()));
}

#[test]
fn an_unlisted_machine_s_records_go_with_its_cursor() {
    let mut db = migrated();
    let tx = write(&mut db).unwrap();
    let (mut session, mut replica) = listed(Reach::Online);
    let sent = snapshot(&LogId::generate(), 1, vec![repository("app", "app")]);
    step(&tx, (&mut session, &mut replica), sent, at(10));

    let outcome = session.listed(BTreeMap::new(), &mut replica);
    let writes = Writes::of(&tx.state(), &session, &outcome.changes, at(20)).unwrap();
    writes.write(&tx);
    tx.commit().unwrap();

    let tx = write(&mut db).unwrap();
    assert_eq!(records::sources(&tx.state()).count(), 0);
    assert_eq!(records::of(&tx.state(), &laptop()).count(), 0);
}

#[test]
fn the_stored_time_trails_only_while_the_records_are_current() {
    let mut db = migrated();
    let tx = write(&mut db).unwrap();
    let (mut session, mut replica) = listed(Reach::Online);
    let sent = snapshot(&LogId::generate(), 1, Vec::new());
    step(&tx, (&mut session, &mut replica), sent, at(0));
    let writes = |session: &Session, now| Writes::of(&tx.state(), session, &[], now).unwrap();

    let trails = TRAILS.as_secs() as i64;
    assert!(writes(&session, at(trails - 1)).is_empty());
    assert_eq!(
        writes(&session, at(trails)).sources[0].last_current,
        at(trails)
    );
    session.lost(at(1));
    assert_eq!(writes(&session, at(trails)).sources[0].last_current, at(1));
    writes(&session, at(trails)).write(&tx);
    assert!(writes(&session, at(10 * trails)).is_empty());
}

#[tokio::test]
async fn a_step_that_lands_after_the_machine_left_writes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, Default::default()).await;
    let phone = MemberId::from("phone".to_owned());
    let joined =
        (hub.store).write(|tx| save_membership(tx, "tablet", "tablet", ("http://hub", HUB_KEY)));
    joined.await.unwrap();
    let (mut session, mut replica) = listed(Reach::Online);
    let sent = snapshot(&LogId::generate(), 1, vec![repository("app", "app")]);
    let outcome = session.delivered(sent, &mut replica);
    let writes = Writes::of(&hub.store.state(), &session, &outcome.changes, at(1)).unwrap();

    assert!(hub.store_others(&phone, writes).await.is_err());

    assert_eq!(records::sources(&hub.store.state()).count(), 0);
}
