use serde::{Deserialize, Serializer};

use rusqlite::Connection;

use super::*;
use crate::{
    log::read::{Columns, select_sql},
    test_support,
};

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
        change: Change::Journal {
            kind: "renamed",
            value,
        },
    }
}

fn after(sequence: i64) -> Query {
    Query::after(Sequence::new(sequence), 100)
}

/// The sequence numbers of `entries`.
fn sequences(entries: &[Entry]) -> Vec<i64> {
    (entries.iter())
        .map(|entry| entry.header.sequence.get())
        .collect()
}

/// The body of entry `sequence` as the log stores it.
fn stored(db: &Connection, sequence: Sequence) -> Result<Vec<u8>> {
    Ok(db.query_row(
        "SELECT body FROM log WHERE sequence=?1",
        [sequence],
        |row| row.get(0),
    )?)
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
            block: None,
        }
    );
    assert_eq!(entries[0].body.as_ref().unwrap().decode::<Record>()?, put);
    assert_eq!(entries[1].header.class, EntryClass::State);
    assert!(entries[1].body.is_none(), "a remove has no body");
    assert_eq!(entries[2].header.class, EntryClass::Journal);
    assert_eq!(
        (&entries[2].header.kind, &entries[2].header.key),
        (&Some("renamed".to_owned()), &None)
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

/// How SQLite plans the read of `query`.
fn plan(db: &Connection, query: &Query) -> Result<String> {
    let (sql, values) = select_sql(query, Columns::Bodies);
    let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
    let steps = statement.query_map(rusqlite::params_from_iter(values), |row| {
        row.get::<_, String>(3)
    })?;
    Ok(steps.collect::<rusqlite::Result<Vec<_>>>()?.join("\n"))
}

#[test]
fn a_read_of_one_class_searches_its_index() -> Result<()> {
    let db = test_support::migrated()?;
    let edits = Query {
        class: Some(EntryClass::Edit),
        ..after(0)
    };

    let plan = plan(&db, &edits)?;
    assert!(plan.contains("log_by_class"), "{plan}");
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

#[test]
fn a_long_body_is_compressed_against_its_class_dictionary() -> Result<()> {
    let mut db = test_support::migrated()?;
    let value = record(40);
    let tx = test_support::write(&mut db)?;
    let sequence = append(
        &tx,
        &NewEntry {
            change: Change::Edit(&value),
            ..journal(None, &value)
        },
    )?;
    tx.commit()?;

    let entry = entries(&db, &after(0))?.remove(0);
    let edits = dictionaries::current(EntryClass::Edit).unwrap().id;
    assert_eq!(entry.header.dictionary, Some(edits));
    assert!(entry.header.compressed, "{:?}", entry.header);
    let packed = rmp_serde::to_vec_named(&value)?;
    assert!(stored(&db, sequence)?.len() < packed.len());
    assert_eq!(entry.body.unwrap().decode::<Record>()?, value);
    Ok(())
}

#[test]
fn a_short_body_is_stored_raw() -> Result<()> {
    let mut db = test_support::migrated()?;
    let value = record(1);
    let packed = rmp_serde::to_vec_named(&value)?;
    assert!(packed.len() < bodies::COMPRESSED_FROM);
    let tx = test_support::write(&mut db)?;
    let sequence = append(&tx, &journal(None, &value))?;
    tx.commit()?;

    let entry = entries(&db, &after(0))?.remove(0);
    assert_eq!(
        (entry.header.dictionary, entry.header.compressed),
        (None, false)
    );
    assert_eq!(stored(&db, sequence)?, packed);
    Ok(())
}

/// Bytes that no compression shrinks, which MessagePack keeps as they are.
struct Noise(Vec<u8>);

impl Serialize for Noise {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

/// `length` bytes of a xorshift generator's output.
fn noise(length: usize) -> Noise {
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let bytes = (0..length).map(|_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state.to_le_bytes()[0]
    });
    Noise(bytes.collect())
}

#[test]
fn a_body_that_does_not_shrink_is_stored_raw() -> Result<()> {
    let mut db = test_support::migrated()?;
    let value = noise(2048);
    let tx = test_support::write(&mut db)?;
    let entry = NewEntry {
        at: at(1),
        space: None,
        thread: None,
        change: Change::Journal {
            kind: "renamed",
            value: &value,
        },
    };
    let sequence = append(&tx, &entry)?;
    tx.commit()?;

    let header = headers(&db, &after(0))?.remove(0);
    assert_eq!((header.dictionary, header.compressed), (None, false));
    assert_eq!(stored(&db, sequence)?, rmp_serde::to_vec_named(&value)?);
    Ok(())
}

/// The IDs of the dictionaries this release ships.
const SHIPPED_IDS: [i64; 4] = [1, 2, 3, 4];

/// The IDs of the dictionaries `db` keeps.
fn kept_dictionaries(db: &Connection) -> Result<Vec<i64>> {
    let mut statement = db.prepare("SELECT id FROM dictionaries ORDER BY id")?;
    let ids = statement.query_map([], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

/// The store at `path`, once a change to its dictionaries that `edit`
/// makes, as an older or newer release might have left them.
async fn reopened_after(path: &std::path::Path, edit: &'static str) -> Result<crate::Store> {
    let store = crate::Store::open(path.to_owned(), &[]).await?;
    store.write(|tx| Ok(tx.execute_batch(edit)?)).await?;
    store.shutdown().await;
    crate::Store::open(path.to_owned(), &[]).await
}

#[tokio::test]
async fn opening_the_store_inserts_each_shipped_dictionary_it_lacks() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("state.db");
    let shipped: Vec<i64> = SHIPPED_IDS.to_vec();

    let reopened = reopened_after(&path, "DELETE FROM dictionaries WHERE id=2").await?;

    assert_eq!(reopened.read(|db| kept_dictionaries(db)).await?, shipped);
    Ok(())
}

#[tokio::test]
async fn opening_the_store_refuses_a_kept_dictionary_unlike_the_shipped_one() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("state.db");

    let edit = "UPDATE dictionaries SET content=x'00' WHERE id=1";
    let refused = reopened_after(&path, edit).await.err().unwrap();

    assert!(
        format!("{refused:#}").contains("another dictionary 1"),
        "{refused:#}"
    );
    Ok(())
}

#[test]
fn a_dictionary_stays_while_an_entry_names_it() -> Result<()> {
    let mut db = test_support::migrated()?;
    db.pragma_update(None, "foreign_keys", true)?;
    let value = record(40);
    let tx = test_support::write(&mut db)?;
    append(&tx, &journal(None, &value))?;
    tx.commit()?;
    let journals = dictionaries::current(EntryClass::Journal).unwrap().id;

    let removed = db.execute("DELETE FROM dictionaries WHERE id=?1", [journals]);
    assert!(removed.is_err(), "{removed:?}");
    Ok(())
}

#[test]
fn a_write_refuses_a_body_larger_than_a_read_accepts() {
    assert!(bodies::ensure_storable(bodies::LARGEST).is_ok());
    let refused = bodies::ensure_storable(bodies::LARGEST + 1).unwrap_err();
    assert!(refused.to_string().contains("larger than"), "{refused:#}");
}

#[test]
fn a_body_holds_an_app_entry_of_the_largest_size_the_app_store_allows() {
    let entry = (shoal_core::config::machine::AppStore::MOST_ENTRY_MIB << 20) as usize;
    let fields = 64 << 10;
    let stored = bodies::ensure_storable(entry + fields);
    assert!(stored.is_ok(), "{stored:?}");
}

#[test]
fn a_body_reads_as_json_with_its_bytes_as_numbers() -> Result<()> {
    let mut db = test_support::migrated()?;
    let value = (record(1), Noise(vec![0, 7, 255]));
    let tx = test_support::write(&mut db)?;
    let entry = NewEntry {
        at: at(1),
        space: None,
        thread: None,
        change: Change::Journal {
            kind: "renamed",
            value: &value,
        },
    };
    append(&tx, &entry)?;
    tx.commit()?;

    let body = entries(&db, &after(0))?.remove(0).body.unwrap();
    let expected = serde_json::json!([
        {"name": "worker", "lines": ["line 0 of the worker's record"]},
        [0, 7, 255]
    ]);
    assert_eq!(body.json()?, expected);
    Ok(())
}
