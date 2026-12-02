use super::*;
use crate::time::UnixTime;
use rusqlite::Connection;
use shoal_store::Store;
use shoal_store::test_support::seeds;

async fn database() -> Result<(tempfile::TempDir, Store)> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.sqlite"), crate::migrations::TESTED).await?;
    store
        .write(|db| {
            seeds::ready_workspace(db, "repo", "workspace", "work")?;
            db.execute_batch(
                "INSERT INTO agent_queue(id,kind,repository_id,plan,env,
                     execution_id,state,space_id,record) VALUES
                 ('launch','launch','repo','{}','{}',NULL,'starting',NULL,'{\"name\":\"launch\",\"agent\":\"codex\",\"created_at\":0,\"seen_at\":99}'),
                 ('opened','launch','repo','{}','{}',NULL,'starting','workspace','{\"name\":\"opened\",\"agent\":\"codex\",\"created_at\":0,\"seen_at\":99}'),
                 ('restore','restore','repo',NULL,'{}','execution','starting','workspace','{\"name\":\"restore\",\"agent\":\"codex\",\"created_at\":0,\"seen_at\":99}');",
            )?;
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
            tx.execute_batch(
                "INSERT INTO agent_queue(id,kind,repository_id,plan,env,
                     execution_id,state,space_id,record) VALUES
                 ('held','launch','repo','{}','{}',NULL,'starting',NULL,'{\"name\":\"held\",\"agent\":\"codex\",\"created_at\":0,\"seen_at\":99}'),
                 ('boundary','launch','repo','{}','{}',NULL,'starting',NULL,'{\"name\":\"boundary\",\"agent\":\"codex\",\"created_at\":0,\"seen_at\":100}'),
                 ('recent','launch','repo','{}','{}',NULL,'starting',NULL,'{\"name\":\"recent\",\"agent\":\"codex\",\"created_at\":0,\"seen_at\":101}'),
                 ('unseen','launch','repo','{}','{}',NULL,'starting',NULL,'{\"name\":\"unseen\",\"agent\":\"codex\",\"created_at\":0}'),
                 ('queued','launch','repo','{}','{}',NULL,'queued',NULL,'{\"name\":\"queued\",\"agent\":\"codex\",\"created_at\":0,\"seen_at\":99}'),
                 ('wrapper','restore','repo',NULL,NULL,'wrapper','starting','workspace','{\"name\":\"wrapper\",\"agent\":\"codex\",\"created_at\":0,\"seen_at\":99}');",
            )?;
            let held = HashSet::from(["held".into()]);
            let failures = expire_starts(tx, &held, UnixTime::from_seconds(100))?;
            assert_eq!(failures.len(), 3);
            assert!(failures.contains(&FailedStart::UnopenedLaunch("launch".into())), "{failures:?}");
            // A launch in a recorded space stays there as failed.
            assert!(failures.contains(&FailedStart::KeptLaunch("workspace".into())), "{failures:?}");
            let kept: String =
                tx.query_row("SELECT id FROM failed_launches", [], |row| row.get(0))?;
            assert_eq!(kept, "opened");
            assert!(failures.contains(&FailedStart::UnstartedRestore(
                "restore".into(),
                "workspace".into()
            )), "{failures:?}");
            assert_eq!(
                remaining(tx)?,
                ["boundary", "held", "queued", "recent", "unseen", "wrapper"]
            );
            assert!(expire_starts(tx, &held, UnixTime::from_seconds(100))?.is_empty());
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
    let failures = store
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
