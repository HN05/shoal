use std::sync::mpsc;

use super::*;
use crate::log::{Query, Sequence, entries};
use crate::store::tests::append_event;

/// Every entry of the log.
fn everything() -> Query {
    Query::after(Sequence::START, 100)
}

/// The sequence numbers of the entries `store`'s readers read.
async fn read_sequences(store: &Store) -> Result<Vec<i64>> {
    let read = store.read_log(|db| entries(db, &everything()));
    let entries = read.await?;
    Ok((entries.iter())
        .map(|entry| entry.header.sequence.get())
        .collect())
}

#[tokio::test]
async fn a_log_read_runs_while_the_store_thread_writes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.db"), &[]).await?;
    store.write(|tx| append_event(tx, "kept")).await?;
    let (writing, written) = tokio::sync::oneshot::channel();
    let (release, released) = mpsc::channel::<()>();
    let writer = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .write(move |tx| {
                    append_event(tx, "pending")?;
                    let _ = writing.send(());
                    Ok(released.recv()?)
                })
                .await
        }
    });
    written.await?;

    // A hang guard: a read that queued behind the write would never end.
    let read = tokio::time::timeout(Duration::from_secs(60), read_sequences(&store));
    assert_eq!(read.await??, [1]);
    assert!(!root.path().join("state.db-shm").try_exists()?);
    release.send(())?;
    writer.await??;
    assert_eq!(read_sequences(&store).await?, [1, 2]);
    Ok(())
}

#[tokio::test]
async fn a_log_read_refuses_writes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.db"), &[]).await?;

    let refused = store
        .read_log(|db| Ok(db.execute("DELETE FROM log", [])?))
        .await
        .unwrap_err();

    assert!(format!("{refused:#}").contains("readonly"), "{refused:#}");
    Ok(())
}

#[tokio::test]
async fn a_cancelled_read_holds_its_place_until_it_ends() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.db"), &[]).await?;
    let (reading, read) = tokio::sync::oneshot::channel();
    let (release, released) = mpsc::channel::<()>();
    let reader = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .read_log(move |_| {
                    let _ = reading.send(());
                    Ok(released.recv()?)
                })
                .await
        }
    });
    read.await?;

    reader.abort();
    let _ = reader.await;
    assert_eq!(store.readers.permits.available_permits(), READERS - 1);
    release.send(())?;
    // A hang guard: the pool gets the place back once the read ends.
    let every = store.readers.permits.acquire_many(READERS as u32);
    let _every = tokio::time::timeout(Duration::from_secs(60), every).await??;
    Ok(())
}

#[tokio::test]
async fn a_log_read_holds_the_records_published_before_it_began() -> Result<()> {
    use crate::test_kinds::{Note, NoteWriter, Notes, SCHEMAS};
    let root = tempfile::tempdir()?;
    let store =
        crate::test_support::unsynced_store_with(root.path().join("state.db"), SCHEMAS).await?;
    store
        .write(|tx| {
            tx.put(&NoteWriter, Note::new("a"));
            Ok(())
        })
        .await?;
    let read = store.read_log(|read| Ok(read.state().get::<Notes>(&"a".into()).is_some()));
    assert!(read.await?, "the read holds the note written before it");
    Ok(())
}
