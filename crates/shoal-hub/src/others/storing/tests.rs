use std::collections::BTreeMap;

use shoal_protocol::subscriptions::{
    catch_up::{Delivery, Reach},
    cursors::LogId,
};

use super::*;
use crate::{
    others::tests::{HUB_KEY, cursor},
    replica::tests::{laptop, repository, snapshot},
    space_outlines::tests::workspace,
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
    let writes = || {
        let held = (&*session, &*replica);
        Writes::of(&tx.state(), held, &outcome.changes, now).unwrap()
    };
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
    let restored = Restored::of(&tx.state());
    let held_to = Held {
        machine: Some(laptop()),
        cursor: Some(cursor(&log, 2)),
        last_current: at(20),
    };
    assert_eq!(
        (restored.held, restored.unread),
        (vec![held_to], Vec::new())
    );
    assert!(restored.outlines.is_empty());
}

#[test]
fn an_unlisted_machine_s_records_go_with_its_cursor() {
    let mut db = migrated();
    let tx = write(&mut db).unwrap();
    let (mut session, mut replica) = listed(Reach::Online);
    let sent = snapshot(&LogId::generate(), 1, vec![repository("app", "app")]);
    step(&tx, (&mut session, &mut replica), sent, at(10));

    let outcome = session.listed(BTreeMap::new(), &mut replica);
    let writes = Writes::of(&tx.state(), (&session, &replica), &outcome.changes, at(20)).unwrap();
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
    let writes =
        |session: &Session, now| Writes::of(&tx.state(), (session, &replica), &[], now).unwrap();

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
    let joined =
        (hub.store).write(|tx| save_membership(tx, "tablet", "tablet", ("http://hub", HUB_KEY)));
    joined.await.unwrap();
    let (mut session, mut replica) = listed(Reach::Online);
    let sent = snapshot(&LogId::generate(), 1, vec![repository("app", "app")]);
    let outcome = session.delivered(sent, &mut replica);
    let writes = Writes::of(
        &hub.store.state(),
        (&session, &replica),
        &outcome.changes,
        at(1),
    )
    .unwrap();

    let phone = MemberId::from("phone".to_owned());
    assert!(hub.store_others(&phone, writes).await.is_err());

    assert_eq!(records::sources(&hub.store.state()).count(), 0);
}

fn outlined(state: &State) -> Vec<String> {
    (outlines::of(state, &laptop()))
        .map(|stored| stored.space.id.to_string())
        .collect()
}

/// The laptop's store after an update of a member that held `spaces` of it.
fn updated(tx: &Write<'_>, spaces: &[&str]) {
    let (mut session, mut replica) = listed(Reach::Online);
    let members = spaces.iter().map(|id| workspace(id, id)).collect();
    let sent = snapshot(&LogId::generate(), 1, members);
    step(tx, (&mut session, &mut replica), sent, at(10));
    records::tests::age(tx);
}

#[test]
fn records_another_release_wrote_leave_their_outlines_and_when_they_were_current() {
    let mut db = migrated();
    let tx = write(&mut db).unwrap();
    updated(&tx, &["fix", "docs"]);

    for restart in 0..2 {
        let restored = Restored::of(&tx.state());

        let held_to = Held {
            machine: Some(laptop()),
            cursor: None,
            last_current: at(10),
        };
        assert_eq!(restored.held, [held_to]);
        assert_eq!(restored.replica.members().count(), 0);
        let names: Vec<_> = (restored.outlines[&laptop()].iter())
            .map(|outline| outline.id.to_string())
            .collect();
        assert_eq!(names, ["docs", "fix"]);
        let unread = if restart == 0 {
            vec![laptop()]
        } else {
            Vec::new()
        };
        assert_eq!(restored.unread, unread);
        for machine in &restored.unread {
            forget_records(&tx, machine);
        }
        assert_eq!(records::of(&tx.state(), &laptop()).count(), 0);
    }
}

#[test]
fn the_first_snapshot_replaces_every_outline_in_its_own_step() {
    for members in [vec![workspace("docs", "docs")], Vec::new()] {
        let mut db = migrated();
        let tx = write(&mut db).unwrap();
        updated(&tx, &["fix", "docs"]);
        forget_records(&tx, &laptop());
        let restored = Restored::of(&tx.state());
        let (mut session, mut replica) = (Session::restored(restored.held), restored.replica);
        let _ = session.opened();
        let sent = members
            .iter()
            .map(|_| "docs".to_owned())
            .collect::<Vec<_>>();

        let snapshot = snapshot(&LogId::generate(), 1, members);
        step(&tx, (&mut session, &mut replica), snapshot, at(20));

        assert_eq!(outlined(&tx.state()), sent);
        assert!(Restored::of(&tx.state()).outlines.is_empty());
    }
}
