use anyhow::Result;
use proptest::prelude::*;
use rusqlite::Connection;
use serde::Serialize;
use shoal_ids::space_ids::SpaceId;

use super::*;
use crate::{
    log::{Change, NewEntry, Sequence, append},
    test_support,
};

/// Noon on day 30, when the resume window began at noon on day 29.
pub(in crate::log) const NOW: i64 = 30 * DAY + 12 * 60 * 60;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

/// A body that grows with `lines`, as an event's does.
fn body(lines: usize) -> Vec<String> {
    (0..lines)
        .map(|line| format!("line {line} of the event"))
        .collect()
}

/// Append an entry of `change` at `seconds` in `space`.
fn add<T: Serialize>(
    db: &mut Connection,
    seconds: i64,
    space: Option<&SpaceId>,
    change: Change<'_, T>,
) -> Result<Sequence> {
    let tx = test_support::write(db)?;
    let sequence = append(
        &tx,
        &NewEntry {
            at: at(seconds),
            space,
            thread: None,
            change,
        },
    )?;
    tx.commit()?;
    Ok(sequence)
}

/// Pack `db` as the sweep does at `now`.
pub(in crate::log) fn pack_at(db: &mut Connection, now: i64) -> Result<()> {
    let days = days(db, packed_before(at(now)))?;
    for day in days {
        let tx = test_support::write(db)?;
        pack_day(&tx, &day)?;
        tx.commit()?;
    }
    Ok(())
}

/// The sequence numbers rows keep.
fn rows(db: &Connection) -> Result<Vec<i64>> {
    let mut statement = db.prepare("SELECT sequence FROM log ORDER BY sequence")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A block's space, class and range of sequence numbers.
type Shelved = (Option<String>, String, i64, i64);

/// Each block's space, class and range of sequence numbers.
fn blocks(db: &Connection) -> Result<Vec<Shelved>> {
    let mut statement = db.prepare(
        "SELECT space,class,first_sequence,last_sequence FROM log_blocks
            ORDER BY first_sequence,space",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn packing_stops_at_the_start_of_the_day_the_resume_window_begins_in() {
    assert_eq!(packed_before(at(NOW)), at(29 * DAY));
    assert_eq!(packed_before(at(30 * DAY)), at(29 * DAY));
    assert_eq!(packed_before(at(30 * DAY - 1)), at(28 * DAY));
}

/// An entry of a thread that takes `size` bytes in a block, as
/// [`Packed::encoded_size`] counts them, or more when its header alone
/// takes more.
fn sized(sequence: i64, size: usize) -> Packed {
    let mut entry = Packed {
        sequence: Sequence::new(sequence),
        at: at(NOW),
        kind: None,
        key: None,
        thread: Some(i64::MAX),
        body: ByteBuf::new(),
    };
    let header = entry.encoded_size();
    entry.body = ByteBuf::from(vec![0; size.saturating_sub(header)]);
    entry
}

/// The sequence numbers of each of `blocks`.
fn split_sequences(blocks: &[Vec<Packed>]) -> Vec<Vec<i64>> {
    (blocks.iter())
        .map(|block| block.iter().map(|entry| entry.sequence.get()).collect())
        .collect()
}

#[test]
fn a_day_fills_a_block_before_it_starts_another() {
    let half = FILLED_AT / 2;
    let entries = vec![sized(1, half), sized(2, half), sized(3, 1)];

    assert_eq!(split_sequences(&split(entries)), [vec![1, 2], vec![3]]);
}

#[test]
fn an_entry_past_a_block_s_size_takes_a_block_of_its_own() {
    let entries = vec![sized(1, 1), sized(2, FILLED_AT + 1), sized(3, 1)];

    assert_eq!(
        split_sequences(&split(entries)),
        [vec![1], vec![2], vec![3]]
    );
}

#[test]
fn many_small_entries_fill_blocks_by_their_headers_too() -> Result<()> {
    let entries: Vec<Packed> = (1..=100_000).map(|sequence| sized(sequence, 0)).collect();

    let blocks = split(entries);

    assert!(blocks.len() > 1, "{} blocks", blocks.len());
    for block in &blocks {
        let encoded = rmp_serde::to_vec_named(block)?.len();
        assert!(
            encoded <= FILLED_AT,
            "{} entries encode to {encoded}",
            block.len()
        );
    }
    Ok(())
}

/// Any entry a block might hold.
fn any_entry() -> impl Strategy<Value = Packed> {
    let text = proptest::option::of("[a-z_]{0,40}");
    let body = proptest::collection::vec(any::<u8>(), 0..300);
    (
        any::<i64>(),
        any::<i64>(),
        text.clone(),
        text,
        proptest::option::of(any::<i64>()),
        body,
    )
        .prop_map(|(sequence, at, kind, key, thread, body)| Packed {
            sequence: Sequence::new(sequence),
            at: UnixTime::from_seconds(at),
            kind,
            key,
            thread,
            body: ByteBuf::from(body),
        })
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn a_block_encodes_to_no_more_than_its_entries_count(
        entries in proptest::collection::vec(any_entry(), 1..8),
    ) {
        let counted: usize = entries.iter().map(Packed::encoded_size).sum();
        let encoded = rmp_serde::to_vec_named(&entries).unwrap().len();
        prop_assert!(encoded <= counted, "{encoded} bytes, counted {counted}");
    }

    #[test]
    fn blocks_hold_every_entry_in_order_and_fill_only_to_their_size(
        sizes in proptest::collection::vec(0..FILLED_AT + FILLED_AT / 2, 0..12),
    ) {
        let entries: Vec<Packed> = (sizes.iter().enumerate())
            .map(|(at, size)| sized(at as i64 + 1, *size))
            .collect();
        let blocks = split(entries);
        let flat: Vec<i64> = split_sequences(&blocks).concat();
        prop_assert_eq!(flat, (1..=sizes.len() as i64).collect::<Vec<_>>());
        for block in &blocks {
            let filled: usize = block.iter().map(Packed::encoded_size).sum();
            prop_assert!(!block.is_empty());
            prop_assert!(block.len() == 1 || filled <= FILLED_AT, "{} entries fill {filled}", block.len());
        }
    }
}

#[test]
fn packing_moves_each_whole_day_of_history_into_a_block_per_space_and_class() -> Result<()> {
    let mut db = test_support::migrated()?;
    let (worker, other) = (SpaceId::from("worker"), SpaceId::from("other"));
    let event = body(20);
    let old = 28 * DAY + 60;
    for (seconds, space) in [(old, &worker), (old, &other), (old + 1, &worker)] {
        add(
            &mut db,
            seconds,
            Some(space),
            Change::Journal {
                kind: "renamed",
                value: &event,
            },
        )?;
    }
    add(&mut db, old, Some(&worker), Change::Edit(&event))?;
    add(
        &mut db,
        old,
        None,
        Change::Journal {
            kind: "renamed",
            value: &event,
        },
    )?;
    let older_day = 27 * DAY;
    add(
        &mut db,
        older_day,
        Some(&worker),
        Change::Journal {
            kind: "renamed",
            value: &event,
        },
    )?;
    // A state entry stays until a snapshot holds it, and a day the resume
    // window reaches stays whole.
    let put = Change::Put {
        kind: "sketches",
        key: "worker",
        value: &event,
    };
    add(&mut db, old, Some(&worker), put)?;
    add(
        &mut db,
        29 * DAY + 1,
        Some(&worker),
        Change::Journal {
            kind: "renamed",
            value: &event,
        },
    )?;

    pack_at(&mut db, NOW)?;

    assert_eq!(rows(&db)?, [7, 8]);
    let space = |space: &str| Some(space.to_owned());
    assert_eq!(
        blocks(&db)?,
        [
            (space("worker"), "journal".to_owned(), 1, 3),
            (space("other"), "journal".to_owned(), 2, 2),
            (space("worker"), "edit".to_owned(), 4, 4),
            (None, "journal".to_owned(), 5, 5),
            (space("worker"), "journal".to_owned(), 6, 6),
        ]
    );
    Ok(())
}

#[test]
fn usage_packs_into_blocks_apart_from_the_journal() -> Result<()> {
    let mut db = test_support::migrated()?;
    let worker = SpaceId::from("worker");
    let event = body(20);
    let old = 28 * DAY + 60;
    let renamed = Change::Journal {
        kind: "renamed",
        value: &event,
    };
    add(&mut db, old, Some(&worker), renamed)?;
    add(&mut db, old + 1, Some(&worker), Change::Usage(&event))?;
    add(&mut db, old + 2, Some(&worker), Change::Usage(&event))?;

    pack_at(&mut db, NOW)?;

    let worker = Some("worker".to_owned());
    assert_eq!(
        blocks(&db)?,
        [
            (worker.clone(), "journal".to_owned(), 1, 1),
            (worker, "usage".to_owned(), 2, 3),
        ]
    );
    Ok(())
}

#[test]
fn packing_again_leaves_the_blocks_as_they_are() -> Result<()> {
    let mut db = test_support::migrated()?;
    let worker = SpaceId::from("worker");
    let event = body(20);
    add(
        &mut db,
        28 * DAY,
        Some(&worker),
        Change::Journal {
            kind: "renamed",
            value: &event,
        },
    )?;
    pack_at(&mut db, NOW)?;
    let packed = blocks(&db)?;

    pack_at(&mut db, NOW)?;

    assert_eq!(blocks(&db)?, packed);
    Ok(())
}

#[tokio::test]
async fn the_store_packs_its_log_as_the_sweep_asks() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.db"), &[]).await?;
    store
        .write(|tx| {
            let event = body(20);
            for seconds in [28 * DAY, 29 * DAY] {
                let entry = NewEntry {
                    at: at(seconds),
                    space: None,
                    thread: None,
                    change: Change::Journal {
                        kind: "renamed",
                        value: &event,
                    },
                };
                append(tx, &entry)?;
            }
            Ok(())
        })
        .await?;

    pack(&store, at(NOW)).await?;

    assert_eq!(store.read(|db| rows(db)).await?, [2]);
    assert_eq!(store.read(|db| blocks(db)).await?.len(), 1);
    Ok(())
}
