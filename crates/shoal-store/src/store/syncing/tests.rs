use anyhow::Result;

use super::sync_file;
use crate::store::tests::append_event;
use crate::store::{Store, Syncs};

#[tokio::test]
async fn a_sync_beside_a_live_store_leaves_its_locks_and_commits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("state.db");
    let store = Store::open_with(path.clone(), &[], Syncs::Kept).await?;
    store.write(|tx| append_event(tx, "first")).await?;
    store.sync().await?;
    let last = store.write(|tx| append_event(tx, "second")).await?;
    store.sync().await?;
    store.shutdown().await;

    let reopened = Store::open(path, &[]).await?;
    assert_eq!(*reopened.watch_log().borrow(), last);
    Ok(())
}

#[test]
fn a_checkpointed_log_that_is_gone_needs_no_sync() -> Result<()> {
    let root = tempfile::tempdir()?;
    sync_file(&root.path().join("state.db-wal"))
}

#[test]
fn a_log_that_cannot_be_synced_fails() -> Result<()> {
    let root = tempfile::tempdir()?;
    let file = root.path().join("file");
    std::fs::write(&file, "")?;
    assert!(sync_file(&file.join("state.db-wal")).is_err());
    Ok(())
}
