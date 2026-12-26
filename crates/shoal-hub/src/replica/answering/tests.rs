use shoal_protocol::subscriptions::{changes::Member, records::Record};
use shoal_store::Write;

use super::*;
use crate::replica::{
    applying::Taken,
    expire_removals, expiry, take_delivery,
    tests::{NOW, age_rows, laptop, repository, snapshot},
};
use crate::test_support::{with_machines, write};
use crate::time::UnixTime;

fn member(id: &str) -> MemberId {
    MemberId::from(id.to_owned())
}

fn key(byte: u8) -> PublicKey {
    PublicKey::try_from([byte; 32].as_slice()).unwrap()
}

/// The laptop's rows after it sent `app` and `tool`, then `app` alone, so
/// the hub numbered `tool`'s removal 2.
fn with_rows(tx: &Write<'_>) {
    let view = LogId::generate();
    let both = vec![repository("app", "app"), repository("tool", "tool")];
    take_delivery(tx, snapshot(&view, 1, both), NOW).unwrap();
    take_delivery(tx, snapshot(&view, 2, vec![repository("app", "app")]), NOW).unwrap();
}

fn following_laptop() -> Follow {
    let mut follow = Follow::default();
    let _ = follow.listed(BTreeMap::from([(laptop(), Reach::Online)]));
    follow
}

fn hub_cursor(state: &State, sequence: i64) -> Cursor {
    Cursor {
        machine: Some(laptop()),
        log: rows::log(state).unwrap().0,
        sequence: Sequence::new(sequence),
    }
}

fn delivered(answer: Option<RecordNews>) -> Delivery {
    match answer {
        Some(RecordNews::Delivery(delivery)) => delivery,
        answer => panic!("the hub answered {answer:?}"),
    }
}

/// Whether the delivery is a snapshot, the number it brings the follower
/// through, and the IDs of the records it holds or changes, each marked
/// with whether it removes the record.
fn described(delivery: &Delivery) -> (bool, i64, Vec<(String, bool)>) {
    let put = |member: &Member| match &member.record {
        Record::Repository(repository) => (repository.id.to_string(), false),
        record => panic!("an unexpected record {record:?}"),
    };
    match delivery {
        Delivery::Snapshot { cursor, members } => (
            true,
            cursor.sequence.get(),
            members.iter().map(put).collect(),
        ),
        Delivery::Batch {
            cursor, changes, ..
        } => {
            let changes = (changes.iter()).map(|change| match change {
                Change::Put(member) => put(member),
                Change::Remove(key) => (key.id.clone(), true),
            });
            (false, cursor.sequence.get(), changes.collect())
        }
    }
}

#[test]
fn a_catch_up_gets_a_snapshot_without_a_cursor_and_the_changes_after_one() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    with_rows(&tx);
    let state = tx.state();
    let mut follow = following_laptop();
    let whole = follow
        .answer(&state, &CatchUp::Snapshot(Some(laptop())))
        .unwrap();
    assert_eq!(
        described(&delivered(whole)),
        (true, 2, vec![("app".to_owned(), false)])
    );
    let after = CatchUp::After(hub_cursor(&state, 1));
    let changes = follow.answer(&state, &after).unwrap();
    assert_eq!(
        described(&delivered(changes)),
        (false, 2, vec![("tool".to_owned(), true)])
    );
}

#[test]
fn a_cursor_of_another_log_or_behind_forgotten_removals_gets_a_snapshot() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    with_rows(&tx);
    expire_removals(&tx, NOW + expiry::REMOVALS_KEPT).unwrap();
    let state = tx.state();
    let mut follow = following_laptop();
    let other_log = Cursor {
        log: LogId::generate(),
        ..hub_cursor(&state, 2)
    };
    for held in [other_log, hub_cursor(&state, 1)] {
        let answer = follow.answer(&state, &CatchUp::After(held)).unwrap();
        assert!(described(&delivered(answer)).0);
    }
    let current = CatchUp::After(hub_cursor(&state, 2));
    let answer = follow.answer(&state, &current).unwrap();
    assert_eq!(described(&delivered(answer)), (false, 2, Vec::new()));
}

#[test]
fn a_catch_up_of_a_machine_the_listing_leaves_out_gets_no_answer() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    with_rows(&tx);
    let mut follow = Follow::default();
    let catch_up = CatchUp::Snapshot(Some(laptop()));
    assert!(follow.answer(&tx.state(), &catch_up).unwrap().is_none());
}

#[test]
fn forwarding_sends_a_record_changed_twice_since_the_last_send_once() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    with_rows(&tx);
    let mut follow = following_laptop();
    let _ = follow.answer(&tx.state(), &CatchUp::Snapshot(Some(laptop())));
    assert!(follow.forward(&tx.state()).unwrap().is_empty());
    let view = LogId::generate();
    for (sequence, name) in [(1, "renamed"), (2, "again")] {
        let members = vec![repository("app", name)];
        take_delivery(&tx, snapshot(&view, sequence, members), NOW).unwrap();
    }
    let forwarded = follow.forward(&tx.state()).unwrap();
    let [Delivery::Batch { after, changes, .. }] = forwarded.as_slice() else {
        panic!("forwarding sent {forwarded:?}");
    };
    let names: Vec<_> = (changes.iter())
        .map(|change| match change {
            Change::Put(member) => match &member.record {
                Record::Repository(repository) => repository.name.clone(),
                _ => None,
            },
            Change::Remove(_) => None,
        })
        .collect();
    assert_eq!(
        (after.get(), described(&forwarded[0]).1, names),
        (2, 4, vec![Some("again".to_owned())])
    );
    assert!(follow.forward(&tx.state()).unwrap().is_empty());
}

/// The desk's snapshot of `members`, numbered `sequence` in `log`.
fn desk_snapshot(log: &LogId, sequence: i64, members: Vec<Member>) -> Delivery {
    Delivery::Snapshot {
        cursor: Cursor {
            machine: Some(member("desk")),
            log: log.clone(),
            sequence: Sequence::new(sequence),
        },
        members,
    }
}

#[test]
fn forwarding_sends_a_machine_that_stayed_unchanged_through_other_forwards_from_where_it_left_off()
{
    let mut db = with_machines(&["laptop", "desk"]);
    let tx = write(&mut db).unwrap();
    with_rows(&tx);
    let mut follow = Follow::default();
    let listing = [(laptop(), Reach::Online), (member("desk"), Reach::Online)];
    let _ = follow.listed(BTreeMap::from(listing));
    let _ = follow.answer(&tx.state(), &CatchUp::Snapshot(Some(laptop())));
    let _ = follow.answer(&tx.state(), &CatchUp::Snapshot(Some(member("desk"))));
    let (laptop_view, desk_view) = (LogId::generate(), LogId::generate());
    for sequence in 1..=2 {
        let members = vec![repository("desk", &format!("desk {sequence}"))];
        take_delivery(&tx, desk_snapshot(&desk_view, sequence, members), NOW).unwrap();
        let forwarded = follow.forward(&tx.state()).unwrap();
        let machines: Vec<_> = (forwarded.iter())
            .map(|delivery| delivery.cursor().machine.clone())
            .collect();
        assert_eq!(machines, [Some(member("desk"))]);
    }
    let renamed = vec![repository("app", "renamed")];
    take_delivery(&tx, snapshot(&laptop_view, 1, renamed), NOW).unwrap();
    let forwarded = follow.forward(&tx.state()).unwrap();
    let [Delivery::Batch { after, .. }] = forwarded.as_slice() else {
        panic!("forwarding sent {forwarded:?}");
    };
    assert_eq!(
        (after.get(), described(&forwarded[0])),
        (2, (false, 5, vec![("app".to_owned(), false)]))
    );
}

#[test]
fn forwarding_after_the_hub_forgot_a_removal_it_had_yet_to_send_sends_a_snapshot() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    with_rows(&tx);
    let mut follow = following_laptop();
    let _ = follow.answer(&tx.state(), &CatchUp::Snapshot(Some(laptop())));
    let view = LogId::generate();
    take_delivery(&tx, snapshot(&view, 1, Vec::new()), NOW).unwrap();
    let later = UnixTime::from_seconds(NOW.seconds() + 2 * 24 * 60 * 60);
    expire_removals(&tx, later).unwrap();
    let forwarded = follow.forward(&tx.state()).unwrap();
    let described: Vec<_> = forwarded.iter().map(described).collect();
    assert_eq!(described, [(true, 3, Vec::new())]);
    assert!(follow.forward(&tx.state()).unwrap().is_empty());
}

#[test]
fn a_listing_is_sent_when_it_changes_and_stops_forwarding_a_machine_it_drops() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    with_rows(&tx);
    let mut follow = following_laptop();
    assert!(
        follow
            .listed(BTreeMap::from([(laptop(), Reach::Online)]))
            .is_none()
    );
    let _ = follow.answer(&tx.state(), &CatchUp::Snapshot(Some(laptop())));
    assert!(follow.listed(BTreeMap::new()).is_some());
    let view = LogId::generate();
    let members = vec![repository("app", "renamed")];
    take_delivery(&tx, snapshot(&view, 1, members), NOW).unwrap();
    assert!(follow.forward(&tx.state()).unwrap().is_empty());
}

#[test]
fn a_listing_leaves_out_the_follower_and_says_since_when_the_rows_last_held_the_others() {
    let mut db = with_machines(&["laptop", "desk", "phone", "tablet", "watch"]);
    let tx = write(&mut db).unwrap();
    let tablets = Delivery::Snapshot {
        cursor: Cursor {
            machine: Some(member("tablet")),
            log: LogId::generate(),
            sequence: Sequence::new(1),
        },
        members: Vec::new(),
    };
    take_delivery(&tx, tablets, UnixTime::from_seconds(50)).unwrap();
    crate::presence::mark(&tx, &member("watch"), UnixTime::from_seconds(70)).unwrap();
    let state = tx.state();
    let pushing = HashSet::from([laptop(), member("desk")]);
    let listed = listing(&state, &key(1), &pushing, &member("phone"));
    let away = |seconds| Reach::Away {
        since: UnixTime::from_seconds(seconds),
    };
    let expected = BTreeMap::from([
        (laptop(), Reach::Online),
        (member("desk"), Reach::Online),
        (member("tablet"), away(50)),
        (member("watch"), away(0)),
    ]);
    assert_eq!(listed, expected);
}

/// The laptop's rows after an update, with a new log, and a follower that
/// asked for them.
fn asked_after_an_update(tx: &Write<'_>) -> (Follow, Option<RecordNews>) {
    age_rows(tx, &[laptop()]);
    rows::log_or_new(tx).unwrap();
    let mut follow = following_laptop();
    let asked = CatchUp::Snapshot(Some(laptop()));
    let answer = follow.answer(&tx.state(), &asked).unwrap();
    (follow, answer)
}

#[test]
fn a_machine_whose_rows_another_release_wrote_is_unreadable_until_it_pushes_again() {
    for members in [vec![repository("app", "app")], Vec::new()] {
        let mut db = with_machines(&["laptop"]);
        let tx = write(&mut db).unwrap();
        with_rows(&tx);

        let (mut follow, answer) = asked_after_an_update(&tx);

        let unreadable = matches!(&answer, Some(RecordNews::Unreadable(m)) if *m == laptop());
        assert!(unreadable, "{answer:?}");
        assert!(follow.forward(&tx.state()).unwrap().is_empty());

        let held = members.iter().map(|_| ("app".to_owned(), false)).collect();
        take_delivery(&tx, snapshot(&LogId::generate(), 1, members), NOW).unwrap();
        let forwarded = follow.forward(&tx.state()).unwrap();

        let through = rows::log(&tx.state()).unwrap().1.get();
        let described: Vec<_> = forwarded.iter().map(described).collect();
        assert_eq!(described, [(true, through, held)]);
        assert!(follow.forward(&tx.state()).unwrap().is_empty());
    }
}

#[test]
fn an_unreadable_machine_without_records_that_pushes_again_is_forwarded() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    take_delivery(&tx, snapshot(&LogId::generate(), 1, Vec::new()), NOW).unwrap();
    let (mut follow, answer) = asked_after_an_update(&tx);
    assert!(
        matches!(answer, Some(RecordNews::Unreadable(_))),
        "{answer:?}"
    );

    let taken = take_delivery(&tx, snapshot(&LogId::generate(), 1, Vec::new()), NOW).unwrap();

    let changed = matches!(&taken, Taken::Applied { rows, .. } if rows.is_empty());
    assert!(changed, "{taken:?}");
    let forwarded = follow.forward(&tx.state()).unwrap();
    assert!(
        matches!(forwarded.as_slice(), [Delivery::Snapshot { .. }]),
        "{forwarded:?}"
    );
}

#[test]
fn a_member_that_never_pushed_is_empty_rather_than_unreadable() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    let (_, answer) = asked_after_an_update(&tx);
    assert_eq!(described(&delivered(answer)), (true, 0, Vec::new()));
}
