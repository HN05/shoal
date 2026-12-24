use super::*;

#[tokio::test]
async fn reuses_connection_and_preserves_sql_errors() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.db"), &[]).await?;
    store
        .run(|db| {
            assert_eq!(
                db.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0))?,
                1
            );
            db.execute_batch(
                "CREATE TEMP TABLE reused(value INTEGER PRIMARY KEY);
                 INSERT INTO reused VALUES (42);",
            )?;
            Ok(())
        })
        .await?;
    assert_eq!(
        store
            .run(|db| Ok(db.query_row("SELECT value FROM reused", [], |r| r.get::<_, i64>(0))?))
            .await?,
        42
    );
    let error = store
        .run(|db| {
            db.execute("INSERT INTO reused VALUES (42)", [])?;
            Ok(())
        })
        .await
        .unwrap_err();
    assert!(
        matches!(error.downcast_ref::<rusqlite::Error>(), Some(rusqlite::Error::SqliteFailure(code, _)) if code.code == rusqlite::ErrorCode::ConstraintViolation)
    );
    store.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn failures_are_never_replayed_and_unfinished_transactions_are_discarded() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("state.db");
    let store = Store::open(path.clone(), &[]).await?;
    store
        .run(|db| {
            db.execute_batch("CREATE TABLE effects(value);")?;
            Ok(())
        })
        .await?;
    for panic in [false, true] {
        let error = store
            .run(move |db| -> Result<()> {
                let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                tx.execute("INSERT INTO effects VALUES (1)", [])?;
                tx.commit()?;
                assert!(!panic, "panic after commit");
                anyhow::bail!("error after commit")
            })
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains(if panic {
                "database worker failed"
            } else {
                "error after commit"
            }),
            "{error}"
        );
    }
    assert!(
        store
            .run(|db| -> Result<()> {
                db.execute_batch("BEGIN IMMEDIATE; INSERT INTO effects VALUES (99);")?;
                anyhow::bail!("unfinished transaction")
            })
            .await
            .is_err()
    );
    store
        .run(|db| {
            assert!(db.is_autocommit());
            assert_eq!(
                db.query_row("SELECT sum(value) FROM effects", [], |r| r.get::<_, i64>(0))?,
                2
            );
            assert_eq!(
                db.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0))?,
                1
            );
            Ok(())
        })
        .await?;
    store.shutdown().await;
    let reopened = Store::open(path, &[]).await?;
    assert_eq!(
        reopened
            .run(|db| Ok(db.query_row("SELECT count(*) FROM effects", [], |r| r.get::<_, i64>(0))?))
            .await?,
        2
    );
    reopened.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn full_queue_waits_and_drains_cancelled_callers_before_shutdown() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.db"), &[]).await?;
    let (entered, waiting) = oneshot::channel();
    let (release, held) = std::sync::mpsc::channel();
    let clone = store.clone();
    let active = tokio::spawn(async move {
        clone
            .run(move |db| {
                let _ = entered.send(());
                held.recv()?;
                db.execute_batch("CREATE TABLE drained(value); INSERT INTO drained VALUES (1);")?;
                Ok(())
            })
            .await
    });
    waiting.await?;
    let mut queued = Vec::new();
    // Submit directly to make saturation deterministic without sleeps.
    for _ in 0..QUEUE_CAPACITY {
        let (send, receive) = oneshot::channel();
        store
            .worker
            .sender
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .try_send(Box::new(move |_, _, _| {
                let _ = send.send(());
            }))
            .unwrap();
        queued.push(receive);
    }
    let clone = store.clone();
    let (ran, cancelled) = std::sync::mpsc::channel::<()>();
    let mut cancelled_caller = Box::pin(async move {
        clone
            .run(move |_| {
                let _ = ran.send(());
                Ok(())
            })
            .await
    });
    let clone = store.clone();
    let mut waiting_caller = Box::pin(async move { clone.run(|_| Ok(())).await });
    shoal_core::test_support::assert_pending(&mut cancelled_caller).await;
    shoal_core::test_support::assert_pending(&mut waiting_caller).await;
    // Cancelling before admission drops the operation without running it.
    drop(cancelled_caller);
    active.abort();
    let clone = store.clone();
    let mut shutdown = Box::pin(async move { clone.shutdown().await });
    shoal_core::test_support::assert_pending(&mut shutdown).await;
    release.send(())?;
    let ((), result) = tokio::join!(shutdown, waiting_caller);
    result?;
    for receive in queued {
        receive.await?;
    }
    assert_eq!(
        cancelled.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Disconnected)
    );
    let error = store.run(|_| Ok(())).await.unwrap_err().to_string();
    assert!(error.contains("shut down"), "{error}");
    store.shutdown().await;
    let reopened = Store::open(root.path().join("state.db"), &[]).await?;
    assert_eq!(
        reopened
            .run(|db| Ok(db.query_row("SELECT value FROM drained", [], |r| r.get::<_, i64>(0))?))
            .await?,
        1
    );
    reopened.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn external_contention_fails_busy_after_a_wait_and_the_store_recovers() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("state.db");
    let store = Store::open(path.clone(), &[]).await?;
    let (locked, waiting) = oneshot::channel();
    let (release, held) = std::sync::mpsc::channel();
    let external = tokio::task::spawn_blocking(move || -> Result<()> {
        let mut db = Connection::open(path)?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let _ = locked.send(());
        held.recv()?;
        tx.rollback()?;
        Ok(())
    });
    waiting.await?;
    let clone = store.clone();
    let claim = async move {
        clone
            .run(move |db| {
                // Contention waits before it fails; the test need not wait
                // that long for the failure.
                let timeout = db.query_row("PRAGMA busy_timeout", [], |r| r.get::<_, i64>(0))?;
                assert!(timeout > 0);
                db.busy_timeout(Duration::ZERO)?;
                let claimed = db
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .and_then(|tx| tx.commit());
                db.busy_timeout(Duration::from_millis(timeout as u64))?;
                claimed?;
                Ok(())
            })
            .await
    };
    let error = claim.await.unwrap_err();
    assert!(
        matches!(error.downcast_ref::<rusqlite::Error>(), Some(rusqlite::Error::SqliteFailure(code, _)) if code.code == rusqlite::ErrorCode::DatabaseBusy)
    );
    release.send(())?;
    external.await??;
    store
        .run(|db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    store.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn a_unit_tallies_a_store_operations_queue_wait_and_run_by_its_line() -> Result<()> {
    use shoal_protocol::profile::{self, Kind};
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.db"), &[]).await?;
    let (entered, waiting) = oneshot::channel();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let clone = store.clone();
    let blocking = tokio::spawn(async move {
        (clone.run(move |_| {
            let _ = entered.send(());
            Ok(held.recv()?)
        }))
        .await
    });
    waiting.await?;
    let sender = store.worker.sender.lock().unwrap().clone().unwrap();
    let read = store.read(|db| select_one(db));
    let line = line!() - 1;
    let queued = profile::within(&None, read);
    let release_once_queued = async {
        while sender.capacity() == QUEUE_CAPACITY {
            tokio::task::yield_now().await;
        }
        release.send(()).unwrap();
    };
    let ((read, tally), ()) = tokio::join!(queued, release_once_queued);
    read?;
    blocking.await??;

    assert!(tally.total(Kind::StoreQueue) > Duration::ZERO);
    assert!(tally.total(Kind::StoreRun) > Duration::ZERO);
    let sources: Vec<String> = (tally.slowest().into_iter())
        .map(|step| step.source.to_string())
        .collect();
    let expected = format!("{}:{line}", file!());
    assert_eq!(sources, [expected.clone(), expected], "{sources:?}");
    Ok(())
}

fn select_one(db: &Connection) -> Result<i64> {
    Ok(db.query_row("SELECT 1", [], |row| row.get(0))?)
}

#[tokio::test]
async fn full_store_wakes_the_monitor_without_a_commit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.db"), &[]).await?;
    let full = store.watch_storage_full();
    let other = store.run::<()>(|_| anyhow::bail!("unrelated")).await;
    assert!(other.is_err());
    assert!(!full.has_changed()?);
    let failed = store
        .run::<()>(|_| {
            Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL),
                None,
            ))
            .context("write")
        })
        .await;
    assert!(failed.is_err());
    assert!(full.has_changed()?);
    store.shutdown().await;
    Ok(())
}

#[test]
fn sqlite_write_errors_report_exhaustion_only_for_space_or_quota() {
    use std::io::ErrorKind;
    let error = anyhow::Error::new(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR_WRITE),
        None,
    ))
    .context("write");
    assert!(storage_full(&error, ErrorKind::QuotaExceeded));
    assert!(storage_full(&error, ErrorKind::StorageFull));
    assert!(!storage_full(&error, ErrorKind::PermissionDenied));
}

#[tokio::test]
async fn sqlite_full_discards_pending_records_and_preserves_commits_on_reopen() -> Result<()> {
    use crate::test_kinds::{Note, NoteWriter, Notes, SCHEMAS};

    let root = tempfile::tempdir()?;
    let path = root.path().join("state.db");
    let store = Store::open_with(path.clone(), SCHEMAS, Syncs::Kept).await?;
    store
        .write(|tx| {
            tx.put(&NoteWriter, Note::new("committed"));
            tx.execute_batch("CREATE TABLE payload(data BLOB)")?;
            Ok(())
        })
        .await?;
    let maximum = store
        .run(|db| {
            let maximum: i64 = db.query_row("PRAGMA max_page_count", [], |row| row.get(0))?;
            db.pragma_update(None, "max_page_count", 1)?;
            Ok(maximum)
        })
        .await?;
    let full = store.watch_storage_full();
    let error = store
        .write(|tx| {
            tx.put(&NoteWriter, Note::new("interrupted"));
            tx.execute("INSERT INTO payload VALUES(zeroblob(1048576))", [])?;
            Ok(())
        })
        .await
        .unwrap_err();
    assert!(storage_full(&error, std::io::ErrorKind::Other), "{error:#}");
    assert!(full.has_changed()?);
    assert!(store.state().get::<Notes>(&"interrupted".into()).is_none());
    store
        .run(move |db| {
            db.pragma_update(None, "max_page_count", maximum)?;
            Ok(())
        })
        .await?;
    store
        .write(|tx| {
            tx.put(&NoteWriter, Note::new("recovered"));
            Ok(())
        })
        .await?;
    store.shutdown().await;
    drop(store);
    let reopened = Store::open_with(path, SCHEMAS, Syncs::Kept).await?;
    let state = reopened.state();
    assert!(state.get::<Notes>(&"committed".into()).is_some());
    assert!(state.get::<Notes>(&"interrupted".into()).is_none());
    assert!(state.get::<Notes>(&"recovered".into()).is_some());
    reopened.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn opening_a_rollback_journal_database_switches_it_to_wal_and_keeps_its_rows() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("state.db");
    let store = Store::open(path.clone(), &[]).await?;
    store
        .run(|db| Ok(db.execute_batch("CREATE TABLE kept(value); INSERT INTO kept VALUES (7);")?))
        .await?;
    store.shutdown().await;
    let mode = |db: &Connection| -> Result<String> {
        Ok(db.query_row("PRAGMA journal_mode", [], |row| row.get(0))?)
    };
    let rollback = Connection::open(&path)?;
    rollback.query_row("PRAGMA journal_mode=DELETE", [], |_| Ok(()))?;
    assert_eq!(mode(&rollback)?, "delete");
    drop(rollback);

    let reopened = Store::open(path, &[]).await?;
    let read = reopened.run(move |db| {
        let kept: i64 = db.query_row("SELECT value FROM kept", [], |row| row.get(0))?;
        Ok((mode(db)?, kept))
    });
    assert_eq!(read.await?, ("wal".to_owned(), 7));
    reopened.shutdown().await;
    Ok(())
}

#[test]
fn a_kept_sync_leaves_commits_to_the_checkpoint() -> Result<()> {
    let root = tempfile::tempdir()?;
    let db = connect(&root.path().join("state.db"), Syncs::Kept)?;
    let level: i64 = db.query_row("PRAGMA synchronous", [], |row| row.get(0))?;
    assert_eq!(level, 1, "NORMAL");
    Ok(())
}
