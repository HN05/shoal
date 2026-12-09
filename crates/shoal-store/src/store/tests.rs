use rusqlite::Connection;
use shoal_protocol::state::WorkspaceState;

use super::*;
use crate::log::Sequence;

#[tokio::test]
async fn approval_records_survive_reopen_and_follow_workspace_ownership() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state.db");
    let store = Store::open(path.clone(), &[]).await.unwrap();
    store.run(|db| {
            db.execute_batch("INSERT INTO repositories(id,number,path,record) VALUES ('repo',1,'/repo','{\"source\":\"/repo\",\"last_used\":1,\"workspaces_dir\":\"/repo\",\"shared_url\":null}');
                BEGIN;
                INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir) VALUES ('workspace','/work','worker','ready','abc','/admin');
                INSERT INTO spaces(id,repository_id,record) VALUES ('workspace','repo','{\"name\":\"worker\",\"created_at\":0}');
                COMMIT;")?;
            Ok(())
        }).await.unwrap();
    let reopened = Store::open(path.clone(), &[]).await.unwrap();
    reopened.run(|db| {
            db.execute("INSERT INTO access_requests(id,space_id,target_key,name,status,record,active,number,decider) VALUES ('request','workspace','pool','default','pending','{}',1,1,'00000000-0000-0000-0000-000000000000')", [])?;
            assert!(db.execute("INSERT INTO access_requests(id,space_id,target_key,name,status,record,active,number,decider) VALUES ('duplicate','workspace','pool','default','pending','{}',1,2,'00000000-0000-0000-0000-000000000000')", []).is_err());
            assert!(db.execute("INSERT INTO access_requests(id,space_id,target_key,name,status,record,active,number,decider) VALUES ('orphan','missing','pool','default','pending','{}',1,3,'00000000-0000-0000-0000-000000000000')", []).is_err());
            assert!(db.execute("INSERT INTO access_requests(id,space_id,target_key,name,status,record,active,number,decider) VALUES ('renumbered','workspace','pool','other','pending','{}',1,1,'00000000-0000-0000-0000-000000000000')", []).is_err());
            Ok(())
        }).await.unwrap();
    Store::open(path, &[])
        .await
        .unwrap()
        .run(|db| {
            let count = |db: &Connection| {
                db.query_row("SELECT COUNT(*) FROM access_requests", [], |row| {
                    row.get::<_, u32>(0)
                })
            };
            assert_eq!(count(db)?, 1);
            let tx = crate::test_support::write(db)?;
            let failed = WorkspaceState::Failed;
            crate::test_support::lifecycles::put_workspace(&tx, &"workspace".into(), failed)?;
            tx.commit()?;
            assert_eq!(count(db)?, 1);
            db.execute("DELETE FROM spaces", [])?;
            assert_eq!(count(db)?, 0);
            Ok(())
        })
        .await
        .unwrap();
}

/// Seed a workspace in each state and an execution, as a daemon that
/// stopped mid-operation leaves them.
fn seed_interrupted_operations(db: &mut Connection) -> Result<()> {
    db.execute_batch(
        "INSERT INTO repositories(id,number,path,record) VALUES ('repo',1,'/repo','{\"source\":\"/repo\",\"last_used\":1,\"workspaces_dir\":\"/repo\",\"shared_url\":null}');",
    )?;
    for state in WorkspaceState::ALL {
        db.execute(
            "INSERT INTO spaces(id,repository_id,record) VALUES (?1,'repo',?2)",
            rusqlite::params![
                state,
                crate::test_support::seeds::space_record(state.as_str())
            ],
        )?;
        db.execute(
            r#"INSERT INTO workspaces(id,path,branch,state,record,base_commit,git_dir)
                VALUES (?1,?1,?1,?1,'{"error":"original error"}','abc','/admin')"#,
            [state],
        )?;
    }
    db.execute_batch(
        "INSERT INTO executions(id,space_id,state) VALUES ('execution','preparing','running');",
    )?;
    Ok(())
}

fn operation_snapshot(db: &mut Connection) -> Result<Vec<String>> {
    let mut rows = crate::test_support::workspace_states(db)?;
    rows.extend(crate::test_support::text_rows(
        db,
        &["SELECT id,state FROM executions"],
    )?);
    rows.sort();
    Ok(rows)
}

#[tokio::test]
async fn current_schema_reopen_preserves_active_operations() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state.db");
    let store = Store::open(path.clone(), &[]).await.unwrap();
    store.run(seed_interrupted_operations).await.unwrap();
    let before = store.run(operation_snapshot).await.unwrap();
    for _ in 0..2 {
        let reopened = Store::open(path.clone(), &[]).await.unwrap();
        assert_eq!(reopened.run(operation_snapshot).await.unwrap(), before);
    }
}

fn repositories(db: &Connection) -> Result<Vec<String>> {
    Ok(db
        .prepare("SELECT id FROM repositories ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

fn insert_repository(db: &Connection, id: &str) -> rusqlite::Result<usize> {
    db.execute(
        "INSERT INTO repositories(id,number,path,record) VALUES (?1,(SELECT COALESCE(MAX(number),0)+1 FROM repositories),?1,'{\"source\":\"/repo\",\"last_used\":1,\"workspaces_dir\":\"/repo\",\"shared_url\":null}')",
        [id],
    )
}

#[tokio::test]
async fn a_read_refuses_writes_and_leaves_the_connection_writable() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path().join("state.db"), &[])
        .await
        .unwrap();
    let refused = store
        .read(|db| Ok(insert_repository(db, "read")?))
        .await
        .unwrap_err();
    assert!(format!("{refused:#}").contains("readonly"), "{refused:#}");
    store
        .write(|db| Ok(insert_repository(db, "written")?))
        .await
        .unwrap();
    assert_eq!(
        store.read(|db| repositories(db)).await.unwrap(),
        ["written"]
    );
}

#[tokio::test]
async fn reads_and_writes_leave_the_statements_reads_keep_parsed() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path().join("state.db"), &[])
        .await
        .unwrap();
    // How many times SQLite parsed the read's cached statement again.
    let reparsed = || {
        store.read(|db| {
            let mut statement = db.prepare_cached("SELECT count(*) FROM repositories")?;
            let _: i64 = statement.query_row([], |row| row.get(0))?;
            Ok(statement.get_status(rusqlite::StatementStatus::RePrepare))
        })
    };

    reparsed().await.unwrap();
    store
        .write(|db| Ok(insert_repository(db, "written")?))
        .await
        .unwrap();
    reparsed().await.unwrap();

    assert_eq!(reparsed().await.unwrap(), 0);
}

#[tokio::test]
async fn a_queued_write_runs_before_what_is_queued_after_it() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path().join("state.db"), &[])
        .await
        .unwrap();

    let queued = store.try_queue_write_unannounced(|tx| Ok(insert_repository(tx, "queued")?));
    let queued = queued.unwrap();
    let later = store.read(|db| repositories(db)).await.unwrap();

    assert_eq!(later, ["queued"]);
    assert_eq!(queued.await.unwrap(), 1);
}

#[tokio::test]
async fn an_unannounced_write_wakes_no_wait_for_changes() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path().join("state.db"), &[])
        .await
        .unwrap();
    let changes = store.watch_changes();

    (store.write_unannounced(|tx| Ok(insert_repository(tx, "unannounced")?)))
        .await
        .unwrap();
    let queued = store.try_queue_write_unannounced(|tx| Ok(insert_repository(tx, "queued")?));
    queued.unwrap().await.unwrap();
    assert!(!changes.has_changed().unwrap());

    (store.write(|tx| Ok(insert_repository(tx, "announced")?)))
        .await
        .unwrap();
    assert!(changes.has_changed().unwrap());
}

#[tokio::test]
async fn an_operation_that_decides_its_outcome_keeps_only_what_it_commits() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path().join("state.db"), &[])
        .await
        .unwrap();
    store
        .write_committing(|tx| {
            insert_repository(&tx, "committed")?;
            tx.commit()
        })
        .await
        .unwrap();
    store
        .write_committing(|tx| Ok(insert_repository(&tx, "dropped")?))
        .await
        .unwrap();
    assert_eq!(
        store.read(|db| repositories(db)).await.unwrap(),
        ["committed"]
    );
}

/// Append a journal entry of `text` in `tx`.
pub(super) fn append_event(tx: &Write<'_>, text: &str) -> Result<Sequence> {
    let value = text.to_owned();
    let entry = crate::log::NewEntry {
        at: shoal_protocol::time::UnixTime::from_seconds(1),
        space: None,
        thread: None,
        change: crate::log::Change::Journal {
            kind: "renamed",
            value: &value,
        },
    };
    crate::log::append(tx, &entry)
}

#[tokio::test]
async fn a_write_that_appends_publishes_its_last_entry_before_its_caller_hears() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path().join("state.db"), &[])
        .await
        .unwrap();
    let log = store.watch_log();
    assert_eq!(*log.borrow(), Sequence::START);

    let last = store
        .write(|tx| {
            append_event(tx, "first")?;
            append_event(tx, "second")
        })
        .await
        .unwrap();

    assert_eq!(last, Sequence::new(2));
    assert_eq!(*log.borrow(), last);
}

#[tokio::test]
async fn a_rolled_back_write_publishes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path().join("state.db"), &[])
        .await
        .unwrap();
    let first = (store.write(|tx| append_event(tx, "first")).await).unwrap();

    let refused = store
        .write(|tx| -> Result<()> {
            append_event(tx, "dropped")?;
            anyhow::bail!("refused")
        })
        .await;

    assert!(refused.is_err());
    assert_eq!(*store.watch_log().borrow(), first);
}

#[tokio::test]
async fn an_opened_store_publishes_the_end_of_its_log() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state.db");
    let store = Store::open(path.clone(), &[]).await.unwrap();
    let last = (store.write(|tx| append_event(tx, "kept")).await).unwrap();
    store.shutdown().await;

    let reopened = Store::open(path, &[]).await.unwrap();
    assert_eq!(*reopened.watch_log().borrow(), last);
}

#[tokio::test]
async fn freeing_pages_gives_the_space_of_deleted_rows_back() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path().join("state.db"), &[])
        .await
        .unwrap();
    let free = || {
        store.read(|db| Ok(db.query_row("PRAGMA freelist_count", [], |row| row.get::<_, i64>(0))?))
    };
    store
        .write(|tx| {
            tx.execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<100)
                    INSERT INTO log(at,class,compressed,body)
                    SELECT 1,'journal',0,randomblob(4000) FROM n;
                DELETE FROM log;",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(free().await.unwrap() > 0);

    store.release_free_pages().await.unwrap();

    assert_eq!(free().await.unwrap(), 0);
}

#[test]
fn a_step_of_freeing_gives_back_at_most_its_pages() -> Result<()> {
    let mut db = crate::test_support::migrated()?;
    let tx = crate::test_support::write(&mut db)?;
    tx.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<100)
            INSERT INTO log(at,class,compressed,body)
            SELECT 1,'journal',0,randomblob(4000) FROM n;
        DELETE FROM log;",
    )?;
    let free = || tx.query_row("PRAGMA freelist_count", [], |row| row.get::<_, i64>(0));
    let before = free()?;

    assert_eq!(free_pages(&tx, 10)?, 10);
    assert_eq!(free()?, before - 10);
    Ok(())
}

#[tokio::test]
async fn a_write_after_a_checkpoint_shrinks_the_write_ahead_log() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state.db");
    let store = Store::open(path.clone(), &[]).await.unwrap();
    let wal = || {
        std::fs::metadata(path.with_extension("db-wal"))
            .unwrap()
            .len()
    };
    let limit = worker::WAL_SIZE_LIMIT as u64;
    // One transaction larger than the limit, which its commit's checkpoint
    // then copies into the database.
    store
        .write(|tx| {
            tx.execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5000)
                    INSERT INTO log(at,class,compressed,body)
                    SELECT 1,'journal',0,randomblob(4000) FROM n;",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(wal() > limit, "the log holds {} bytes", wal());

    store
        .write(|tx| Ok(tx.execute_batch("DELETE FROM log WHERE sequence = 1")?))
        .await
        .unwrap();

    assert!(wal() <= limit, "the log holds {} bytes", wal());
}
