use std::collections::BTreeMap;

use shoal_protocol::subscriptions::{
    changes::{Change, Member},
    cursors::{Cursor, LogId},
    records::{Record, RecordKey},
};

use super::*;

fn laptop() -> MemberId {
    MemberId::from("laptop".to_owned())
}

fn cursor(log: &LogId, sequence: i64) -> Cursor {
    Cursor {
        machine: Some(laptop()),
        log: log.clone(),
        sequence: Sequence::new(sequence),
    }
}

fn repository(id: &str, name: &str) -> Member {
    let mut repository = shoal_protocol::test_support::repository(id, "/checkouts".as_ref());
    repository.name = Some(name.to_owned());
    Member {
        record: Record::Repository(repository),
        spaces: Vec::new(),
    }
}

const NOW: UnixTime = UnixTime::from_seconds(100);

/// The rows `taken` applied over `held`, by kind and ID.
fn after(held: &[StoredRow], taken: &Taken) -> Vec<StoredRow> {
    let mut rows: BTreeMap<(String, String), StoredRow> = (held.iter())
        .map(|row| ((row.kind.clone(), row.id.clone()), row.clone()))
        .collect();
    if let Taken::Applied { rows: changed, .. } = taken {
        for row in changed {
            rows.insert((row.kind.clone(), row.id.clone()), row.clone());
        }
    }
    rows.into_values().collect()
}

fn holding(rows: &[StoredRow]) -> Held<'_> {
    (rows.iter())
        .map(|row| ((row.kind.clone(), row.id.clone()), row))
        .collect()
}

fn changed(taken: &Taken) -> Vec<(String, Sequence, bool)> {
    match taken {
        Taken::Applied { rows, .. } => (rows.iter())
            .map(|row| (row.id.clone(), row.sequence, row.removed()))
            .collect(),
        other => panic!("expected applied rows, got {other:?}"),
    }
}

fn snapshot(log: &LogId, sequence: i64, members: Vec<Member>) -> Delivery {
    Delivery::Snapshot {
        cursor: cursor(log, sequence),
        members,
    }
}

#[test]
fn a_snapshot_after_a_restart_numbers_only_the_records_that_differ() {
    let (first, second) = (LogId::generate(), LogId::generate());
    let held = Vec::new();
    let members = vec![repository("app", "app"), repository("tool", "tool")];
    let taken = take(
        &holding(&held),
        None,
        snapshot(&first, 4, members),
        Sequence::new(1),
        NOW,
    );
    let held = after(&held, &taken.unwrap());

    let members = vec![repository("app", "app"), repository("tool", "renamed")];
    let pushed = cursor(&first, 4);
    let delivery = snapshot(&second, 1, members);
    let taken = take(
        &holding(&held),
        Some(&pushed),
        delivery,
        Sequence::new(2),
        NOW,
    )
    .unwrap();
    assert_eq!(
        changed(&taken),
        [("tool".to_owned(), Sequence::new(2), false)]
    );
    let Taken::Applied { pushed, .. } = taken else {
        unreachable!()
    };
    assert_eq!(pushed, cursor(&second, 1));
}

#[test]
fn a_snapshot_marks_each_record_it_lacks_removed() {
    let log = LogId::generate();
    let members = vec![repository("app", "app"), repository("tool", "tool")];
    let taken = take(
        &holding(&[]),
        None,
        snapshot(&log, 1, members),
        Sequence::new(1),
        NOW,
    );
    let held = after(&[], &taken.unwrap());
    let delivery = snapshot(&log, 2, vec![repository("app", "app")]);
    let pushed = cursor(&log, 1);
    let taken = take(
        &holding(&held),
        Some(&pushed),
        delivery,
        Sequence::new(2),
        NOW,
    )
    .unwrap();
    assert_eq!(
        changed(&taken),
        [("tool".to_owned(), Sequence::new(2), true)]
    );
    let held = after(&held, &taken);
    let marker = held.iter().find(|row| row.id == "tool").unwrap();
    assert_eq!(marker.removed_at, Some(NOW));
}

#[test]
fn a_batch_puts_a_removed_record_again_and_ignores_a_removal_of_one_never_held() {
    let log = LogId::generate();
    let taken = take(
        &holding(&[]),
        None,
        snapshot(&log, 1, vec![]),
        Sequence::new(1),
        NOW,
    );
    let held = after(&[], &taken.unwrap());
    let unknown = RecordKey {
        kind: shoal_protocol::subscriptions::records::RecordKind::Thread,
        id: "9".into(),
    };
    let delivery = Delivery::Batch {
        after: Sequence::new(1),
        cursor: cursor(&log, 2),
        changes: vec![
            Change::Remove(unknown),
            Change::Put(Box::new(repository("app", "app"))),
        ],
    };
    let pushed = cursor(&log, 1);
    let taken = take(
        &holding(&held),
        Some(&pushed),
        delivery,
        Sequence::new(2),
        NOW,
    )
    .unwrap();
    assert_eq!(
        changed(&taken),
        [("app".to_owned(), Sequence::new(2), false)]
    );
}

#[test]
fn a_batch_that_skips_past_the_held_cursor_or_names_another_log_is_refused() {
    let log = LogId::generate();
    let pushed = cursor(&log, 3);
    let batch = |log: &LogId, after| Delivery::Batch {
        after: Sequence::new(after),
        cursor: cursor(log, 9),
        changes: Vec::new(),
    };
    for delivery in [batch(&log, 5), batch(&LogId::generate(), 3)] {
        let taken = take(
            &holding(&[]),
            Some(&pushed),
            delivery,
            Sequence::new(1),
            NOW,
        )
        .unwrap();
        assert!(matches!(taken, Taken::Refused), "{taken:?}");
    }
}

#[test]
fn a_batch_older_than_the_held_cursor_changes_nothing() {
    let log = LogId::generate();
    let pushed = cursor(&log, 5);
    let delivery = Delivery::Batch {
        after: Sequence::new(2),
        cursor: cursor(&log, 3),
        changes: vec![Change::Put(Box::new(repository("app", "app")))],
    };
    let taken = take(
        &holding(&[]),
        Some(&pushed),
        delivery,
        Sequence::new(1),
        NOW,
    )
    .unwrap();
    assert!(matches!(taken, Taken::Held), "{taken:?}");
}

#[test]
fn a_snapshot_marks_a_row_of_a_kind_this_release_lacks_removed_when_it_lacks_it() {
    let log = LogId::generate();
    let put = Change::Put(Box::new(repository("app", "app")));
    let kept = kept_messages::keep(&put).unwrap();
    let mut future = StoredRow::kept(&laptop(), put.key(), kept, None, Sequence::new(1));
    future.kind = "future".to_owned();
    let held = [future];
    let delivery = snapshot(&log, 2, Vec::new());
    let taken = take(&holding(&held), None, delivery, Sequence::new(5), NOW).unwrap();
    assert_eq!(
        changed(&taken),
        [("app".to_owned(), Sequence::new(5), true)]
    );
}
