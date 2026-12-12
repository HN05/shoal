use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use super::*;
use crate::kinds::{Info, Kind, KindInfo, Writer};
use crate::schema::{FieldChange, RecordEdit, Schema, Step};
use crate::test_kinds::{Note, NoteWriter, Notes, SCHEMAS};
use crate::{Store, test_support::unsynced_store_with};

fn path(dir: &TempDir) -> PathBuf {
    dir.path().join("state.db")
}

async fn put_notes(store: &Store, ids: &'static [&'static str]) -> Result<()> {
    store
        .write(move |tx| {
            for id in ids {
                tx.put(&NoteWriter, Note::new(id));
            }
            Ok(())
        })
        .await
}

fn ids(store: &Store) -> Vec<String> {
    let state = store.state();
    state.all::<Notes>().map(|note| note.id.clone()).collect()
}

/// The sequence number of the latest snapshot the store at `path` keeps.
fn latest_at(path: &Path) -> Result<Option<Sequence>> {
    let db = rusqlite::Connection::open(path)?;
    Ok(latest(&db)?.map(|snapshot| snapshot.sequence))
}

/// Text of `bytes` hex digits that zstd cannot shrink much, from `seed`.
fn noise(seed: u64, bytes: usize) -> String {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..bytes)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            char::from_digit((state % 16) as u32, 16).unwrap()
        })
        .collect()
}

#[tokio::test]
async fn a_snapshot_splits_a_kind_into_parts_below_sqlites_limit_on_a_value() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = unsynced_store_with(path(&dir), SCHEMAS).await?;
    store
        .write(|tx| {
            for seed in 0..40 {
                let note = Note {
                    text: noise(seed, 8 << 10),
                    ..Note::new(&format!("n{seed:02}"))
                };
                tx.put(&NoteWriter, note);
            }
            Ok(())
        })
        .await?;
    let state = store.state();
    drop(store);
    let mut db = rusqlite::Connection::open(path(&dir))?;
    db.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH, 64 << 10)?;
    let whole = build_in_parts(&state, usize::MAX)?;
    let tx = db.transaction()?;
    let refused = insert(&tx, &whole);
    assert!(refused.is_err(), "a kind in one row fits the limit");
    drop(tx);
    let tx = db.transaction()?;
    assert!(insert(&tx, &build_in_parts(&state, 16 << 10)?)?);
    tx.commit()?;
    let snapshot = latest(&db)?.unwrap();
    let notes: Vec<_> = (snapshot.kinds.iter())
        .filter(|kind| kind.kind == "notes")
        .collect();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].records.len(), 40);
    Ok(())
}

#[tokio::test]
async fn a_reopened_store_rebuilds_its_records_from_the_snapshot_and_the_tail() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = unsynced_store_with(path(&dir), SCHEMAS).await?;
    put_notes(&store, &["a", "b"]).await?;
    store.take_snapshot().await?;
    let snapshot = store.state().sequence();
    store
        .write(|tx| {
            tx.remove(&NoteWriter, &crate::Key::from("a"));
            tx.put(&NoteWriter, Note::new("c"));
            Ok(())
        })
        .await?;
    let before = store.state();
    drop(store);
    assert_eq!(latest_at(&path(&dir))?, Some(snapshot));
    let reopened = unsynced_store_with(path(&dir), SCHEMAS).await?;
    assert_eq!(ids(&reopened), ["b", "c"]);
    assert_eq!(reopened.state().sequence(), before.sequence());
    Ok(())
}

#[tokio::test]
async fn a_clean_shutdown_takes_a_snapshot_of_the_last_state() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = unsynced_store_with(path(&dir), SCHEMAS).await?;
    put_notes(&store, &["a"]).await?;
    let last = store.state().sequence();
    store.shutdown().await;
    assert_eq!(latest_at(&path(&dir))?, Some(last));
    Ok(())
}

#[tokio::test]
async fn a_clean_shutdown_after_only_removals_takes_a_snapshot() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = unsynced_store_with(path(&dir), SCHEMAS).await?;
    put_notes(&store, &["a", "b"]).await?;
    store.shutdown().await;
    let reopened = unsynced_store_with(path(&dir), SCHEMAS).await?;
    let removed = reopened.write(|tx| Ok(tx.remove(&NoteWriter, &crate::Key::from("a"))));
    assert!(removed.await?);
    let last = reopened.state().sequence();
    reopened.shutdown().await;
    assert_eq!(latest_at(&path(&dir))?, Some(last));
    Ok(())
}

#[tokio::test]
async fn retention_removes_the_state_entries_a_snapshot_holds_and_records_the_last() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = unsynced_store_with(path(&dir), SCHEMAS).await?;
    put_notes(&store, &["a"]).await?;
    store.take_snapshot().await?;
    let held = store.state().sequence();
    put_notes(&store, &["b"]).await?;
    let later = shoal_protocol::time::UnixTime::now() + std::time::Duration::from_secs(60);
    store
        .write(move |tx| crate::log::forget::forget_state_before(tx, later))
        .await?;
    let (forgotten, kept) = store
        .read(|db| {
            let kept: i64 =
                db.query_row("SELECT count(*) FROM log WHERE class='state'", [], |row| {
                    row.get(0)
                })?;
            Ok((
                crate::log::forgotten(db, crate::log::EntryClass::State)?,
                kept,
            ))
        })
        .await?;
    assert_eq!((forgotten, kept), (held, 1));
    drop(store);
    let reopened = unsynced_store_with(path(&dir), SCHEMAS).await?;
    assert_eq!(ids(&reopened), ["a", "b"]);
    Ok(())
}

#[test]
fn a_snapshot_older_than_the_latest_is_not_inserted() -> Result<()> {
    let db = crate::test_support::migrated()?;
    let built = |sequence| Built {
        sequence: Sequence::new(sequence),
        rows: vec![Row {
            kind: "notes".to_owned(),
            part: 0,
            version: 1,
            records: compress(&[]).unwrap(),
        }],
    };
    assert!(insert(&db, &built(5))?);
    assert!(!insert(&db, &built(3))?);
    assert!(insert(&db, &built(5))?);
    assert_eq!(
        latest(&db)?.map(|snapshot| snapshot.sequence),
        Some(Sequence::new(5))
    );
    Ok(())
}

/// An item as the first version of the upgrades schema held it.
#[derive(Serialize, Deserialize)]
struct ItemV1 {
    id: String,
    text: String,
}

/// An item once version 2 renamed its text to its body.
#[derive(Serialize, Deserialize)]
struct ItemV2 {
    id: String,
    body: String,
}

enum ItemsV1 {}
struct ItemV1Writer;
enum ItemsV2 {}
struct ItemV2Writer;

impl Writer for ItemV1Writer {
    type Kind = ItemsV1;
}

impl Writer for ItemV2Writer {
    type Kind = ItemsV2;
}

static UPGRADES_V1: Schema = Schema {
    name: "upgrades",
    package: "crates/shoal-store",
    version: 1,
    floor: 1,
    migrations: &[],
    rebuilds: &[],
    generated: "",
    kinds: &[&Info::<ItemsV1>::NEW],
    table_references: &[],
};

static V1: crate::Schemas = &[&UPGRADES_V1];
static V2: crate::Schemas = &[&UPGRADES_V2];

static UPGRADES_V2: Schema = Schema {
    version: 2,
    floor: 1,
    migrations: &[(
        2,
        "",
        Some(Step::Records(&[RecordEdit::Field {
            kind: "items",
            path: &["text"],
            change: FieldChange::Rename("body"),
        }])),
    )],
    kinds: &[&Info::<ItemsV2>::NEW],
    ..UPGRADES_V1
};

impl Kind for ItemsV1 {
    type Record = ItemV1;
    type Writer = ItemV1Writer;
    const NAME: &'static str = "items";

    fn info() -> &'static dyn KindInfo {
        &Info::<ItemsV1>::NEW
    }

    fn schema() -> &'static Schema {
        &UPGRADES_V1
    }

    fn key(item: &ItemV1) -> crate::Key {
        crate::Key::new(item.id.as_str())
    }
}

impl Kind for ItemsV2 {
    type Record = ItemV2;
    type Writer = ItemV2Writer;
    const NAME: &'static str = "items";

    fn info() -> &'static dyn KindInfo {
        &Info::<ItemsV2>::NEW
    }

    fn schema() -> &'static Schema {
        &UPGRADES_V2
    }

    fn key(item: &ItemV2) -> crate::Key {
        crate::Key::new(item.id.as_str())
    }
}

#[tokio::test]
async fn an_upgrade_migrates_the_snapshot_and_the_tail_before_decoding_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = unsynced_store_with(path(&dir), V1).await?;
    let item = |id: &str| ItemV1 {
        id: id.into(),
        text: format!("text of {id}"),
    };
    let (first, second) = (item("a"), item("b"));
    store
        .write(move |tx| {
            tx.put(&ItemV1Writer, first);
            Ok(())
        })
        .await?;
    store.take_snapshot().await?;
    store
        .write(move |tx| {
            tx.put(&ItemV1Writer, second);
            Ok(())
        })
        .await?;
    drop(store);
    let upgraded = unsynced_store_with(path(&dir), V2).await?;
    let state = upgraded.state();
    let bodies: Vec<_> = state
        .all::<ItemsV2>()
        .map(|item| item.body.as_str())
        .collect();
    assert_eq!(bodies, ["text of a", "text of b"]);
    let versions = upgraded
        .read(|db| {
            let snapshot = latest(db)?;
            let items = snapshot.and_then(|snapshot| {
                let mut kinds = snapshot.kinds.into_iter();
                kinds.find(|kind| kind.kind == "items")
            });
            Ok(items.map(|items| items.version))
        })
        .await?;
    assert_eq!(versions, Some(2));
    Ok(())
}
