use super::*;
use crate::time::UnixTime;
use rusqlite::Connection;
use shoal_store::Store;
use shoal_store::test_support::seeds;

/// A queue entry of repository `repo` a test records, with the time its
/// start was last seen.
struct Row {
    entry: crate::queue::store::seeds::QueueEntry,
    record: serde_json::Value,
}

impl Row {
    /// A launch the daemon starts.
    fn launch(id: &str, state: QueueState, space: Option<&str>, seen: Option<i64>) -> Self {
        let entry = crate::queue::store::seeds::QueueEntry {
            repository: Some("repo".into()),
            space: space.map(Into::into),
            ..crate::queue::store::seeds::QueueEntry::new(id, QueueKind::Launch, state)
        };
        let record = serde_json::json!({
            "kind": "launch", "entry": stored_entry(id, seen), "plan": {"launch": {}}, "env": {},
        });
        Self { entry, record }
    }

    /// A starting restore of `execution` in `workspace`, which the daemon
    /// starts with an environment, or else a waiting wrapper carries out.
    fn restore(id: &str, execution: &str, started_here: bool) -> Self {
        let entry = crate::queue::store::seeds::QueueEntry {
            repository: Some("repo".into()),
            space: Some("workspace".into()),
            execution: Some(execution.into()),
            ..crate::queue::store::seeds::QueueEntry::new(
                id,
                QueueKind::Restore,
                QueueState::Starting,
            )
        };
        let mut record =
            serde_json::json!({"kind": "restore", "entry": stored_entry(id, Some(99))});
        if started_here {
            record["env"] = serde_json::json!({});
        }
        Self { entry, record }
    }
}

/// What every entry keeps, named `id`, of codex, last seen at `seen`.
fn stored_entry(id: &str, seen: Option<i64>) -> serde_json::Value {
    let mut entry = serde_json::json!({"name": id, "agent": "codex", "created_at": 0});
    if let Some(seen) = seen {
        entry["seen_at"] = seen.into();
    }
    entry
}

fn row(db: &Connection, row: Row) -> Result<()> {
    crate::queue::store::seeds::queue_entry_with(db, &row.entry, row.record)
}

async fn database() -> Result<(tempfile::TempDir, Store)> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.sqlite"), crate::migrations::TESTED).await?;
    store
        .write(|db| {
            seeds::ready_workspace(db, "repo", "workspace", "work")?;
            let launch = |id, space| Row::launch(id, QueueState::Starting, space, Some(99));
            row(db, launch("launch", None))?;
            row(db, launch("opened", Some("workspace")))?;
            row(db, Row::restore("restore", "execution", true))?;
            Ok(())
        })
        .await?;
    Ok((root, store))
}

fn remaining(db: &Connection) -> Result<Vec<String>> {
    Ok(db
        .prepare("SELECT id FROM agent_queue ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

#[tokio::test]
async fn expiry_commits_deletions_and_returns_only_reportable_failures() -> Result<()> {
    let (_root, store) = database().await?;
    store
        .write(|tx| {
            let starting = |id, seen| Row::launch(id, QueueState::Starting, None, seen);
            row(tx, starting("held", Some(99)))?;
            row(tx, starting("boundary", Some(100)))?;
            row(tx, starting("recent", Some(101)))?;
            row(tx, starting("unseen", None))?;
            row(
                tx,
                Row::launch("queued", QueueState::Queued, None, Some(99)),
            )?;
            row(tx, Row::restore("wrapper", "wrapper", false))?;
            let held = HashSet::from(["held".into()]);
            let (failures, follow_ups) = expire_starts(tx, &held, UnixTime::from_seconds(100))?;
            assert_eq!(failures.len(), 3);
            // An ended launch frees its place in the queue.
            assert_eq!(follow_ups, FollowUps::wake_queue());
            assert!(
                failures.contains(&FailedStart::UnopenedLaunch("launch".into())),
                "{failures:?}"
            );
            // A launch in a recorded space stays there as failed.
            assert!(
                failures.contains(&FailedStart::KeptLaunch("workspace".into())),
                "{failures:?}"
            );
            let state = tx.state();
            let kept: Vec<String> = (crate::queue::failures::stored::all(&state))
                .map(|failed| failed.id.to_string())
                .collect();
            assert_eq!(kept, ["opened"]);
            assert!(
                failures.contains(&FailedStart::UnstartedRestore(
                    "restore".into(),
                    "workspace".into()
                )),
                "{failures:?}"
            );
            assert_eq!(
                remaining(tx)?,
                ["boundary", "held", "queued", "recent", "unseen", "wrapper"]
            );
            let again = expire_starts(tx, &held, UnixTime::from_seconds(100))?;
            assert_eq!(again, (Vec::new(), FollowUps::default()));
            Ok(())
        })
        .await
}

#[tokio::test]
async fn a_failed_deletion_rolls_back_the_whole_expiry() -> Result<()> {
    let (_root, store) = database().await?;
    // Fail the second deletion regardless of the query's row order.
    store
        .write(|db| {
            Ok(db.execute_batch(
                "CREATE TRIGGER fail_expiry AFTER DELETE ON agent_queue
                 WHEN (SELECT count(*) FROM agent_queue) = 1
                 BEGIN SELECT RAISE(ABORT, 'expiry rejected'); END;",
            )?)
        })
        .await?;
    store
        .write(|tx| expire_starts(tx, &HashSet::new(), UnixTime::from_seconds(100)))
        .await
        .expect_err("expiry must fail on the second deletion");
    store
        .write(|db| {
            assert_eq!(remaining(db)?, ["launch", "opened", "restore"]);
            Ok(db.execute_batch("DROP TRIGGER fail_expiry;")?)
        })
        .await?;
    let (failures, _) = store
        .write(|tx| expire_starts(tx, &HashSet::new(), UnixTime::from_seconds(100)))
        .await?;
    assert_eq!(failures.len(), 3);
    store
        .read(|db| {
            assert!(remaining(db)?.is_empty());
            Ok(())
        })
        .await
}
