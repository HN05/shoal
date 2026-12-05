use serde_json::{Value, json};
use shoal_protocol::{
    change_log::{EntryClass, Sequence},
    time::UnixTime,
};
use shoal_store::log::{Change, NewEntry, Query};

use super::*;

/// An entry of `change`, of no space.
fn of_space<'a>(change: Change<'a, Value>) -> NewEntry<'a, Value> {
    NewEntry {
        at: UnixTime::from_seconds(5),
        space: None,
        thread: None,
        change,
    }
}

#[tokio::test]
async fn an_entry_carries_its_header_and_its_body_as_json() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = shoal_store::test_support::unsynced_store(root.path().join("state.db")).await?;
    let record = json!({"name": "worker", "lines": ["first", "second"], "number": 3});
    let value = record.clone();
    store
        .write(move |tx| {
            let (kind, key) = ("spaces", "worker");
            let put = Change::Put {
                kind,
                key,
                value: &value,
            };
            log::append(tx, &of_space(put))?;
            log::append(tx, &of_space(Change::Remove { kind, key }))
        })
        .await?;

    let query = Query::after(Sequence::START, 10);
    let read = store.read_log(move |db| log::entries(db, &query)).await?;
    let entries: Vec<Entry> = read.into_iter().map(entry).collect::<Result<_>>()?;

    assert_eq!(entries.len(), 2);
    let put = &entries[0];
    assert_eq!(
        (put.sequence, put.at, put.class),
        (
            Sequence::new(1),
            UnixTime::from_seconds(5),
            EntryClass::State
        )
    );
    assert_eq!(
        (put.kind.as_deref(), put.key.as_deref()),
        (Some("spaces"), Some("worker"))
    );
    assert_eq!(put.body, Some(record));
    assert_eq!(entries[1].body, None);
    Ok(())
}

#[test]
fn a_read_of_state_entries_from_before_what_retention_removed_is_refused() {
    let query = |after: i64, class: Option<EntryClass>| Query {
        class,
        ..Query::after(Sequence::new(after), 10)
    };
    let forgotten = Sequence::new(7);
    assert!(refuse_forgotten(&query(6, None), forgotten).is_err());
    assert!(refuse_forgotten(&query(6, Some(EntryClass::State)), forgotten).is_err());
    assert!(refuse_forgotten(&query(6, Some(EntryClass::Journal)), forgotten).is_ok());
    assert!(refuse_forgotten(&query(7, None), forgotten).is_ok());
}
