use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use super::*;
use crate::{
    log::{
        Change, EntryClass, NewEntry, append,
        pack::tests::{NOW, pack_at},
    },
    migrations::CORE,
    test_support,
};

const DAY: i64 = 24 * 60 * 60;

/// What an entry says, whether a row or a block keeps it: its header but
/// for how its body is stored, and its body.
type Said = (
    i64,
    UnixTime,
    EntryClass,
    Option<String>,
    Option<String>,
    Option<SpaceId>,
    Option<i64>,
    Option<Vec<String>>,
);

fn said(entries: Vec<Entry>) -> Result<Vec<Said>> {
    (entries.into_iter())
        .map(|entry| {
            let header = entry.header;
            let body = entry.body.map(|body| body.decode()).transpose()?;
            Ok((
                header.sequence.get(),
                header.at,
                header.class,
                header.kind,
                header.key,
                header.space,
                header.thread,
                body,
            ))
        })
        .collect()
}

/// A log of two spaces' and Shoal's own entries of every class, over days
/// that packing at [`NOW`] packs and days it leaves, with bodies that tell
/// them apart.
fn varied() -> Result<Connection> {
    let mut db = test_support::migrated()?;
    let (worker, other) = (SpaceId::from("worker"), SpaceId::from("other"));
    let tx = test_support::write(&mut db)?;
    let spaces = [Some(&worker), Some(&other), None, Some(&worker)];
    for (number, day) in [26, 27, 28, 28, 29, 30].into_iter().enumerate() {
        for (offset, space) in spaces.iter().enumerate() {
            let body: Vec<String> = (0..number + offset * 7)
                .map(|line| format!("line {line} of entry {number}.{offset}"))
                .collect();
            let change = match (number + offset) % 3 {
                0 => Change::Journal {
                    kind: ["renamed", "moved", "gone"][(number + 2 * offset) % 3],
                    value: &body,
                },
                1 => Change::Edit(&body),
                _ => Change::Put {
                    kind: "records",
                    key: "key",
                    value: &body,
                },
            };
            let thread = space.and(Some(offset as i64));
            let entry = NewEntry {
                at: UnixTime::from_seconds(day * DAY + offset as i64),
                space: *space,
                thread,
                change,
            };
            append(&tx, &entry)?;
        }
    }
    tx.commit()?;
    Ok(db)
}

/// The kinds a read may name.
const KINDS: [Option<&[&str]>; 3] = [None, Some(&["renamed"]), Some(&["moved", "records"])];

/// Every read of `db`'s entries by each space, class, kind, time, cursor,
/// order and limit.
fn every_read(db: &Connection) -> Result<Vec<(Query, Vec<Said>)>> {
    let last = last_sequence(db)?.get();
    let times = [
        (None, None),
        (Some(28 * DAY), None),
        (None, Some(29 * DAY + 2)),
    ];
    let mut reads = Vec::new();
    for space in [None, Some("worker"), Some("other")] {
        for class in [None, Some(EntryClass::Journal), Some(EntryClass::State)] {
            for kinds in KINDS {
                for (since, until) in times {
                    for cursor in 0..=last + 1 {
                        for limit in [1, 4] {
                            let filtered = Query {
                                space: space.map(SpaceId::from),
                                class,
                                kinds: kinds.map(|kinds| {
                                    kinds.iter().map(|kind| (*kind).to_owned()).collect()
                                }),
                                since: since.map(UnixTime::from_seconds),
                                until: until.map(UnixTime::from_seconds),
                                ..Query::after(Sequence::new(cursor), limit)
                            };
                            let newest = Query {
                                after: Sequence::START,
                                before: Some(Sequence::new(cursor)),
                                order: Order::NewestFirst,
                                ..filtered.clone()
                            };
                            for query in [filtered, newest] {
                                let read = said(entries(db, &query)?)?;
                                reads.push((query, read));
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(reads)
}

#[test]
fn every_read_returns_the_same_entries_once_history_is_packed() -> Result<()> {
    let mut db = varied()?;
    let unpacked = every_read(&db)?;

    pack_at(&mut db, NOW)?;

    let blocks: i64 = db.query_row("SELECT count(*) FROM log_blocks", [], |row| row.get(0))?;
    assert!(blocks > 1, "{blocks} blocks");
    let newest_read = (unpacked.iter())
        .filter(|(query, read)| query.order == Order::NewestFirst && !read.is_empty())
        .count();
    assert!(newest_read > 0, "every newest-first read was empty");
    for ((query, before), (_, after)) in unpacked.iter().zip(every_read(&db)?) {
        assert_eq!(before, &after, "{query:?}");
    }
    Ok(())
}

#[test]
fn a_newest_first_read_returns_the_newest_entries_before_its_cursor() -> Result<()> {
    let mut db = varied()?;
    pack_at(&mut db, NOW)?;
    let journal = Query {
        class: Some(EntryClass::Journal),
        ..Query::after(Sequence::START, 100)
    };
    let mut sequences: Vec<i64> = (entries(&db, &journal)?.iter())
        .map(|entry| entry.header.sequence.get())
        .collect();
    let cursor = sequences[sequences.len() - 2];

    let newest = Query {
        before: Some(Sequence::new(cursor)),
        order: Order::NewestFirst,
        limit: 3,
        ..journal
    };

    sequences.retain(|sequence| *sequence < cursor);
    sequences.reverse();
    sequences.truncate(3);
    let read: Vec<i64> = (entries(&db, &newest)?.iter())
        .map(|entry| entry.header.sequence.get())
        .collect();
    assert_eq!(read, sequences);
    Ok(())
}

#[test]
fn a_packed_entry_s_header_names_its_block() -> Result<()> {
    let mut db = varied()?;
    pack_at(&mut db, NOW)?;

    let all = Query::after(Sequence::START, 100);
    let headers = headers(&db, &all)?;
    let first = &headers[0];
    assert!(first.block.is_some() && first.compressed, "{first:?}");
    let entries: Vec<Header> = (entries(&db, &all)?.into_iter())
        .map(|entry| entry.header)
        .collect();
    assert_eq!(headers, entries);
    Ok(())
}

#[test]
fn a_reference_finds_its_entry_in_a_block_or_a_row() -> Result<()> {
    let mut db = varied()?;
    let all = Query::after(Sequence::START, 100);
    let unpacked = said(entries(&db, &all)?)?;
    pack_at(&mut db, NOW)?;

    for said_before in &unpacked {
        let found = entry(&db, Sequence::new(said_before.0))?;
        assert_eq!(
            said(found.into_iter().collect())?,
            std::slice::from_ref(said_before)
        );
    }
    let after_last = Sequence::new(last_sequence(&db)?.get() + 1);
    assert!(entry(&db, after_last)?.is_none());
    Ok(())
}

#[test]
fn references_find_their_entries_in_blocks_and_rows_together() -> Result<()> {
    let mut db = varied()?;
    let all = Query::after(Sequence::START, 100);
    let unpacked = said(entries(&db, &all)?)?;
    pack_at(&mut db, NOW)?;

    let after_last = last_sequence(&db)?.get() + 1;
    // Every third entry, out of order, with one that names no entry.
    let mut named: Vec<Sequence> = (unpacked.iter().step_by(3))
        .map(|said| Sequence::new(said.0))
        .rev()
        .collect();
    named.push(Sequence::new(after_last));
    let expected: Vec<Said> = unpacked.into_iter().step_by(3).collect();
    assert_eq!(said(entries_at(&db, &named)?)?, expected);
    Ok(())
}

#[test]
fn a_block_keeps_fewer_bytes_than_its_entries_did() -> Result<()> {
    let mut db = test_support::migrated()?;
    let path = test_support::records::records_dir(&CORE)?.join("log.journal.samples.json");
    let samples: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(path)?)?;
    let worker = SpaceId::from("worker");
    let tx = test_support::write(&mut db)?;
    for sample in &samples {
        let entry = NewEntry {
            at: UnixTime::from_seconds(28 * DAY),
            space: Some(&worker),
            thread: None,
            change: Change::Journal {
                kind: "renamed",
                value: sample,
            },
        };
        append(&tx, &entry)?;
    }
    tx.commit()?;
    let rows: i64 = db.query_row("SELECT sum(length(body)) FROM log", [], |row| row.get(0))?;

    pack_at(&mut db, NOW)?;

    let block: i64 = db.query_row("SELECT sum(length(body)) FROM log_blocks", [], |row| {
        row.get(0)
    })?;
    let shown = format!(
        "{} entries kept {rows} bytes in rows, and {block} in their block",
        samples.len()
    );
    assert!(block * 5 < rows, "{shown}");
    Ok(())
}

/// An entry `sequence` a read found, with a body.
fn found_at(sequence: i64) -> Found {
    Found {
        header: Header {
            sequence: Sequence::new(sequence),
            at: UnixTime::from_seconds(0),
            class: EntryClass::Journal,
            kind: None,
            key: None,
            space: None,
            thread: None,
            dictionary: None,
            compressed: false,
            block: None,
        },
        body: Some(Kept::Unpacked(Vec::new())),
    }
}

/// A page of the read after `after` up to `limit`, which rows start with
/// `rows`.
fn page(after: i64, limit: u32, columns: Columns, rows: &[i64]) -> Page {
    let query = Query::after(Sequence::new(after), limit);
    Page::new(
        &query,
        columns,
        rows.iter().copied().map(found_at).collect(),
    )
}

fn page_sequences(page: &Page) -> Vec<i64> {
    (page.entries.iter())
        .map(|found| found.header.sequence.get())
        .collect()
}

#[test]
fn a_full_page_ends_before_a_block_that_starts_after_its_last_entry() {
    let full = page(0, 2, Columns::Bodies, &[5, 9]);
    assert!(full.ends_before(Sequence::new(10)));
    assert!(
        !full.ends_before(Sequence::new(7)),
        "a block may hold entry 7"
    );

    let short = page(0, 3, Columns::Bodies, &[5, 9]);
    assert!(!short.ends_before(Sequence::new(10)), "the page has room");
}

#[test]
fn a_page_keeps_the_first_entries_after_its_cursor_in_order() {
    let mut page = page(3, 3, Columns::Bodies, &[8, 9]);

    page.add([2, 3, 4, 7, 10].into_iter().map(found_at));

    assert_eq!(page_sequences(&page), [4, 7, 8]);
}

#[test]
fn a_page_of_headers_keeps_no_body_from_a_block() {
    let mut page = page(0, 10, Columns::Headers, &[]);

    page.add([1].into_iter().map(found_at));

    assert!(page.entries[0].body.is_none());
}

/// Where each of the entries 1, 2, … is kept: 0 for a row, or else the
/// number of its block.
fn places() -> impl proptest::strategy::Strategy<Value = Vec<usize>> {
    proptest::collection::vec(0usize..5, 0..40)
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn a_page_holds_the_first_entries_after_its_cursor_wherever_they_are_kept(
        places in places(),
        after in 0i64..42,
        limit in 1u32..12,
    ) {
        let numbered = || (1..).zip(places.iter().copied());
        let blocks: std::collections::BTreeMap<usize, Vec<i64>> = numbered()
            .filter(|(_, place)| *place > 0)
            .fold(Default::default(), |mut blocks, (sequence, place)| {
                blocks.entry(place).or_insert_with(Vec::new).push(sequence);
                blocks
            });
        // What the rows' read returns, and the blocks its read selects in
        // the order of their first entries.
        let rows: Vec<i64> = numbered()
            .filter(|(sequence, place)| *place == 0 && *sequence > after)
            .map(|(sequence, _)| sequence)
            .take(limit as usize)
            .collect();
        let mut starts: Vec<blocks::Start> = (blocks.iter())
            .filter(|(_, held)| held.last().is_some_and(|last| *last > after))
            .map(|(id, held)| blocks::Start { id: *id as i64, nearest: Sequence::new(held[0]) })
            .collect();
        starts.sort_by_key(|start| start.nearest);

        let filled = page(after, limit, Columns::Bodies, &rows)
            .fill(starts, |start| {
                let held = &blocks[&(start.id as usize)];
                Ok(held.iter().copied().map(found_at).collect())
            })
            .unwrap();

        let expected: Vec<i64> = (1..=places.len() as i64)
            .filter(|sequence| *sequence > after)
            .take(limit as usize)
            .collect();
        let sequences: Vec<i64> = filled.iter().map(|found| found.header.sequence.get()).collect();
        proptest::prop_assert_eq!(sequences, expected);
    }
}
