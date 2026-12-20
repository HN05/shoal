use std::sync::Arc;

use anyhow::Result;
use tempfile::TempDir;

use super::*;
use crate::kinds::{Kind, Stored};
use crate::log::{self, Packed};
use crate::test_kinds::{Note, NoteWriter, Notes, SCHEMAS};
use crate::{Store, test_support::unsynced_store_with};
use shoal_protocol::time::UnixTime;

async fn store() -> Result<(TempDir, Store)> {
    let dir = tempfile::tempdir()?;
    let store = unsynced_store_with(dir.path().join("state.db"), SCHEMAS).await?;
    Ok((dir, store))
}

fn body(note: Note) -> Result<Vec<u8>> {
    let record: Stored = Arc::new(note);
    Notes::info().encode(&record)
}

#[tokio::test]
async fn a_change_the_log_lacks_fails_the_check() -> Result<()> {
    let (_dir, store) = store().await?;
    let base = store.state();
    let mut changed = State::clone(&base);
    changed
        .kind_mut(Notes::info())
        .insert(Arc::new(Note::new("a")));
    let touched = BTreeSet::from([(Notes::NAME, Key::from("a"))]);
    let checked = store
        .write(move |tx| after_commit(tx, &base, &changed, &touched))
        .await;
    let error = format!("{:#}", checked.unwrap_err());
    assert!(error.contains("notes a is missing"), "{error}");
    Ok(())
}

#[tokio::test]
async fn an_entry_the_live_state_lacks_fails_the_next_commit() -> Result<()> {
    let (_dir, store) = store().await?;
    store
        .write(|tx| {
            let stray = Packed::Put(body(Note::new("stray"))?);
            log::append_state(tx, UnixTime::now(), None, Notes::NAME, "stray", stray)?;
            Ok(())
        })
        .await?;
    let next = store
        .write(|tx| {
            tx.put(&NoteWriter, Note::new("a"));
            Ok(())
        })
        .await;
    let error = format!("{:#}", next.unwrap_err());
    assert!(error.contains("notes stray is left over"), "{error}");
    Ok(())
}

#[tokio::test]
async fn commits_around_a_snapshot_pass_the_checks() -> Result<()> {
    let (_dir, store) = store().await?;
    for id in ["a", "b"] {
        store
            .write(move |tx| {
                tx.put(&NoteWriter, Note::new(id));
                Ok(())
            })
            .await?;
    }
    store.take_snapshot().await?;
    store
        .write(|tx| {
            tx.remove(&NoteWriter, &Key::from("a"));
            Ok(())
        })
        .await?;
    let state = store.state();
    assert_eq!(state.all::<Notes>().count(), 1);
    Ok(())
}
