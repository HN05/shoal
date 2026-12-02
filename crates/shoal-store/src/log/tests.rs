use serde::Deserialize;

use super::*;
use crate::test_support;

/// A record whose body grows with its lines.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Record {
    name: String,
    lines: Vec<String>,
}

fn record(lines: usize) -> Record {
    Record {
        name: "worker".into(),
        lines: (0..lines)
            .map(|line| format!("line {line} of the worker's record"))
            .collect(),
    }
}

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn journal<'a>(space: Option<&'a SpaceId>, value: &'a Record) -> NewEntry<'a, Record> {
    NewEntry {
        at: at(1),
        space,
        thread: None,
        change: Change::Journal(value),
    }
}

fn after(sequence: i64) -> Query {
    Query {
        after: Sequence::new(sequence),
        space: None,
        class: None,
        limit: 100,
    }
}

/// The sequence numbers of `entries`.
fn sequences(entries: &[Entry]) -> Vec<i64> {
    (entries.iter())
        .map(|entry| entry.header.sequence.get())
        .collect()
}

#[test]
fn entries_read_back_in_order_with_their_headers_and_bodies() -> Result<()> {
    let mut db = test_support::migrated()?;
    let space = SpaceId::from("worker");
    let (put, event) = (record(1), record(2));
    let tx = test_support::write(&mut db)?;
    let changes = [
        NewEntry {
            at: at(10),
            space: Some(&space),
            thread: Some(7),
            change: Change::Put {
                kind: "spaces",
                key: "worker",
                value: &put,
            },
        },
        NewEntry {
            at: at(11),
            space: Some(&space),
            thread: None,
            change: Change::Remove {
                kind: "spaces",
                key: "worker",
            },
        },
        journal(None, &event),
    ];
    for change in &changes {
        append(&tx, change)?;
    }
    tx.commit()?;

    let entries = entries(&db, &after(0))?;
    assert_eq!(sequences(&entries), [1, 2, 3]);
    assert_eq!(
        entries[0].header,
        Header {
            sequence: Sequence::new(1),
            at: at(10),
            class: EntryClass::State,
            kind: Some("spaces".into()),
            key: Some("worker".into()),
            space: Some(space.clone()),
            thread: Some(7),
            dictionary: None,
            compressed: false,
        }
    );
    assert_eq!(entries[0].body.as_ref().unwrap().decode::<Record>()?, put);
    assert_eq!(entries[1].header.class, EntryClass::State);
    assert!(entries[1].body.is_none(), "a remove has no body");
    assert_eq!(entries[2].header.class, EntryClass::Journal);
    assert_eq!(
        (&entries[2].header.kind, &entries[2].header.key),
        (&None, &None)
    );
    assert_eq!(entries[2].body.as_ref().unwrap().decode::<Record>()?, event);
    Ok(())
}

#[test]
fn a_read_returns_the_first_entries_after_its_sequence_of_its_space_and_class() -> Result<()> {
    let mut db = test_support::migrated()?;
    let (worker, other) = (SpaceId::from("worker"), SpaceId::from("other"));
    let value = record(1);
    let tx = test_support::write(&mut db)?;
    for space in [&worker, &other, &worker, &worker, &worker] {
        append(&tx, &journal(Some(space), &value))?;
    }
    let edit = NewEntry {
        change: Change::Edit(&value),
        ..journal(Some(&worker), &value)
    };
    append(&tx, &edit)?;
    tx.commit()?;

    let of_worker = Query {
        space: Some(worker.clone()),
        class: Some(EntryClass::Journal),
        limit: 2,
        ..after(1)
    };
    assert_eq!(sequences(&entries(&db, &of_worker)?), [3, 4]);
    let edits = Query {
        class: Some(EntryClass::Edit),
        ..after(0)
    };
    assert_eq!(sequences(&entries(&db, &edits)?), [6]);
    assert_eq!(sequences(&entries(&db, &after(6))?), Vec::<i64>::new());
    Ok(())
}

#[test]
fn headers_are_the_entries_without_their_bodies() -> Result<()> {
    let mut db = test_support::migrated()?;
    let value = record(40);
    let tx = test_support::write(&mut db)?;
    append(&tx, &journal(None, &value))?;
    tx.commit()?;

    let headers = headers(&db, &after(0))?;
    let entries = entries(&db, &after(0))?;
    assert_eq!(headers, [entries[0].header.clone()]);
    Ok(())
}

#[test]
fn a_rolled_back_transaction_leaves_no_entry() -> Result<()> {
    let mut db = test_support::migrated()?;
    let value = record(1);
    let tx = test_support::write(&mut db)?;
    append(&tx, &journal(None, &value))?;
    drop(tx);

    assert_eq!(sequences(&entries(&db, &after(0))?), Vec::<i64>::new());
    assert_eq!(last_sequence(&db)?, Sequence::START);
    Ok(())
}
