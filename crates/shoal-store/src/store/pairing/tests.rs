use super::*;
use crate::store::{Store, Taken, readers};
use crate::test_kinds::{Note, NoteWriter, Notes, SCHEMAS};
use crate::test_support::unsynced_store_with;

async fn put_note(store: &Store, name: &'static str) -> Result<()> {
    store
        .write(move |tx| {
            tx.put(&NoteWriter, Note::new(name));
            Ok(())
        })
        .await
}

#[tokio::test]
async fn a_snapshot_with_unpublished_records_runs_nothing() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("state.db");
    let store = unsynced_store_with(path.clone(), SCHEMAS).await?;
    put_note(&store, "first").await?;
    let behind = Live::new(SCHEMAS, store.state().as_ref().clone(), Taken::NONE, 0);
    let mut db = readers::connect(&path)?;
    let holds = |name: &'static str| {
        move |read: &Read<'_>| Ok(read.state().get::<Notes>(&name.into()).is_some())
    };

    let paired = read(&*db.transaction()?, &behind, holds("first"))?;
    assert!(matches!(paired, Paired::Read(true)));

    put_note(&store, "second").await?;
    let unpublished = read(&*db.transaction()?, &behind, holds("second"))?;
    assert!(matches!(unpublished, Paired::Unpublished(_)));
    let published = read(&*db.transaction()?, &store.live, holds("second"))?;
    assert!(matches!(published, Paired::Read(true)));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reads_beside_writes_pair_each_snapshot_with_its_records() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = unsynced_store_with(root.path().join("state.db"), SCHEMAS).await?;
    let writing = tokio::spawn({
        let store = store.clone();
        async move {
            for number in 0..200 {
                let write = move |tx: &crate::Write<'_>| {
                    tx.put(&NoteWriter, Note::new(&format!("note-{number}")));
                    Ok(())
                };
                store.write(write).await?;
            }
            Ok::<_, anyhow::Error>(())
        }
    });
    while !writing.is_finished() {
        let read = store.read(|read| {
            let logged: Option<crate::log::Sequence> = read.query_row(
                "SELECT MAX(sequence) FROM log WHERE class='state'",
                [],
                |row| row.get(0),
            )?;
            Ok((logged, read.state().sequence()))
        });
        let (logged, published) = read.await?;
        if let Some(logged) = logged {
            assert_eq!(logged, published);
        }
    }
    writing.await?
}

#[test]
fn a_queued_write_counts_until_it_drops() {
    let writes = QueuedWrites::default();
    assert!(!writes.any());
    let (first, second) = (writes.begin(), writes.begin());
    drop(first);
    assert!(writes.any());
    drop(second);
    assert!(!writes.any());
}
