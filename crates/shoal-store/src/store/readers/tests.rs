use std::sync::mpsc;

use super::*;
use crate::log::{Query, Sequence, entries};
use crate::store::tests::append_event;

/// Every entry of the log.
fn everything() -> Query {
    Query {
        after: Sequence::START,
        space: None,
        class: None,
        limit: 100,
    }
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
