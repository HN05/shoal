use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use super::*;
use crate::{
    log::{
        Change, NewEntry, Query, append, entries, entry,
        pack::tests::{NOW, pack_at},
    },
    test_support,
};

const DAY: i64 = 24 * 60 * 60;

/// A log whose entries 1 to 3 a block of `worker`'s packs, entry 4
/// another space's block, and entry 5 a row keeps.
fn packed() -> Result<Connection> {
    let mut db = test_support::migrated()?;
    let (worker, other) = (SpaceId::from("worker"), SpaceId::from("other"));
    let event = vec!["an event".to_owned(); 20];
    let tx = test_support::write(&mut db)?;
    let old = UnixTime::from_seconds(28 * DAY);
    let new = UnixTime::from_seconds(NOW);
    for (at, space) in [
        (old, &worker),
        (old, &worker),
        (old, &worker),
        (old, &other),
        (new, &worker),
    ] {
        let entry = NewEntry {
            at,
            space: Some(space),
            thread: None,
            change: Change::Journal {
                kind: "renamed",
                value: &event,
            },
        };
        append(&tx, &entry)?;
    }
    tx.commit()?;
    pack_at(&mut db, NOW)?;
    Ok(db)
}

/// The sequence numbers of every entry the log keeps.
fn kept(db: &Connection) -> Result<Vec<i64>> {
    let all = Query::after(Sequence::START, 100);
    Ok((entries(db, &all)?.iter())
        .map(|entry| entry.header.sequence.get())
        .collect())
}

/// Each block's range of sequence numbers.
fn ranges(db: &Connection) -> Result<Vec<(i64, i64)>> {
    let mut statement =
        db.prepare("SELECT first_sequence,last_sequence FROM log_blocks ORDER BY first_sequence")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn remove_all(db: &mut Connection, sequences: &[i64]) -> Result<()> {
    let sequences: Vec<Sequence> = sequences.iter().copied().map(Sequence::new).collect();
    let tx = test_support::write(db)?;
    remove(&tx, &sequences)?;
    tx.commit()?;
    Ok(())
}

#[test]
fn removing_part_of_a_block_writes_it_again_with_the_rest() -> Result<()> {
    let mut db = packed()?;
    assert_eq!(ranges(&db)?, [(1, 3), (4, 4)]);

    remove_all(&mut db, &[1, 5])?;

    assert_eq!(kept(&db)?, [2, 3, 4]);
    assert_eq!(ranges(&db)?, [(2, 3), (4, 4)]);
    let left = entry(&db, Sequence::new(3))?.unwrap();
    assert_eq!(left.body.unwrap().decode::<Vec<String>>()?.len(), 20);
    assert!(entry(&db, Sequence::new(1))?.is_none());
    Ok(())
}

#[test]
fn removing_every_entry_of_a_block_removes_the_block() -> Result<()> {
    let mut db = packed()?;

    remove_all(&mut db, &[1, 2, 3])?;

    assert_eq!(kept(&db)?, [4, 5]);
    assert_eq!(ranges(&db)?, [(4, 4)]);
    Ok(())
}

#[test]
fn removing_an_entry_the_log_lacks_changes_nothing() -> Result<()> {
    let mut db = packed()?;

    remove_all(&mut db, &[9])?;

    assert_eq!(kept(&db)?, [1, 2, 3, 4, 5]);
    assert_eq!(ranges(&db)?, [(1, 3), (4, 4)]);
    Ok(())
}

/// Entries `sequences` of a block.
fn held(sequences: &[i64]) -> Vec<Packed> {
    (sequences.iter())
        .map(|&sequence| Packed {
            sequence: Sequence::new(sequence),
            at: UnixTime::from_seconds(0),
            kind: None,
            key: None,
            thread: None,
            body: serde_bytes::ByteBuf::new(),
        })
        .collect()
}

fn sequences_of(entries: Option<Vec<Packed>>) -> Option<Vec<i64>> {
    entries.map(|entries| entries.iter().map(|entry| entry.sequence.get()).collect())
}

#[test]
fn a_block_keeps_the_entries_a_removal_does_not_name() {
    let removed = BTreeSet::from([Sequence::new(2), Sequence::new(9)]);

    assert_eq!(
        sequences_of(super::kept(held(&[1, 2, 3]), &removed)),
        Some(vec![1, 3])
    );
    assert_eq!(
        sequences_of(super::kept(held(&[2]), &removed)),
        Some(vec![])
    );
}

#[test]
fn a_block_that_loses_no_entry_is_left_as_it_is() {
    let removed = BTreeSet::from([Sequence::new(9)]);

    assert_eq!(sequences_of(super::kept(held(&[1, 2]), &removed)), None);
}

#[test]
fn removing_a_whole_stream_uses_block_headers_for_the_last_sequence() -> Result<()> {
    let mut db = packed()?;
    let tx = test_support::write(&mut db)?;
    tx.execute("UPDATE log_blocks SET body=x'00' WHERE space='worker'", [])?;
    let removed = remove_stream(
        &tx,
        Some(&"worker".into()),
        EntryClass::Journal,
        Some(UnixTime::from_seconds(NOW)),
        1,
    )?;
    assert_eq!(removed, Some(Sequence::new(3)));
    assert_eq!(kept(&tx)?, [4, 5]);
    Ok(())
}
