use shoal_core::test_support::stalls::guard;
use std::sync::mpsc;

use super::*;
use crate::log::{Query, Sequence, entries};
use crate::store::tests::append_event;

fn everything() -> Query {
    Query::after(Sequence::START, 100)
}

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
    let read = guard("the read beside the write", read_sequences(&store));
    assert_eq!(read.await?, [1]);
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
    let _every = guard("every reader's place", every).await?;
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

#[tokio::test]
async fn a_read_runs_while_a_write_holds_its_transaction_open() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.db"), &[]).await?;
    let (writing, written) = tokio::sync::oneshot::channel();
    let (release, released) = mpsc::channel::<()>();
    let writer = tokio::spawn({
        let store = store.clone();
        async move {
            let write = move |tx: &Write<'_>| {
                append_event(tx, "pending")?;
                let _ = writing.send(());
                Ok(released.recv()?)
            };
            store.write(write).await
        }
    });
    written.await?;

    let last = || store.read(|read| crate::log::last_sequence(read));
    // A hang guard: a read that queued behind the write would never end.
    let before = guard("the read beside the write", last()).await?;
    assert_eq!(before, Sequence::START);
    release.send(())?;
    writer.await??;
    assert_eq!(last().await?, Sequence::new(1));
    Ok(())
}

#[tokio::test]
async fn a_read_that_panics_discards_only_its_connection() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.db"), &[]).await?;
    let opens = || {
        store
            .worker
            .opens
            .load(std::sync::atomic::Ordering::Relaxed)
    };
    store.read(|_| Ok(())).await?;
    assert_eq!(store.readers.idle.lock().unwrap().len(), 1);

    let failed = store.read(|_| -> Result<()> { panic!("a read") }).await;
    assert!(failed.is_err());
    assert_eq!(store.readers.idle.lock().unwrap().len(), 0);

    store.read(|_| Ok(())).await?;
    store.write(|tx| append_event(tx, "after")).await?;
    assert_eq!(opens(), 1, "the writer keeps its connection");
    Ok(())
}

#[tokio::test]
async fn shutdown_waits_for_a_running_read_and_leaves_no_log() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("state.db");
    let store = Store::open(path.clone(), &[]).await?;
    store.write(|tx| append_event(tx, "kept")).await?;
    let (reading, read) = tokio::sync::oneshot::channel();
    let (release, released) = mpsc::channel::<()>();
    let reader = tokio::spawn({
        let store = store.clone();
        async move {
            let read = move |_: &Read<'_>| {
                let _ = reading.send(());
                Ok(released.recv()?)
            };
            store.read(read).await
        }
    });
    read.await?;

    let mut shutdown = Box::pin(store.shutdown());
    shoal_core::test_support::assert_pending(&mut shutdown).await;
    release.send(())?;
    shutdown.await;
    reader.await??;
    assert!(!path.with_extension("db-wal").try_exists()?);
    assert!(store.read(|_| Ok(())).await.is_err());
    Ok(())
}
