//! The task that takes a snapshot whenever a commit finds the log's tail
//! outgrew the last one. It holds the store only weakly and ends with the
//! store's last handle.
use std::sync::{Arc, Mutex, Weak};

use anyhow::{Context, Result};
use rusqlite::Connection;
use tokio::task::JoinHandle;

use super::worker::{Access, Announce, Worker};
use super::{Live, Taken};

/// The running snapshot task, which dropping stops.
pub(super) struct Snapshots(Mutex<Option<JoinHandle<()>>>);

impl Snapshots {
    /// Start taking a snapshot of `live` each time a commit asks for one,
    /// through `worker`, while both last.
    pub fn start(worker: &Arc<Worker>, live: &Arc<Live>) -> Self {
        let due = live.due.clone();
        let (worker, live): (Weak<Worker>, Weak<Live>) =
            (Arc::downgrade(worker), Arc::downgrade(live));
        let task = tokio::spawn(async move {
            loop {
                due.notified().await;
                let (Some(worker), Some(live)) = (worker.upgrade(), live.upgrade()) else {
                    return;
                };
                if let Err(error) = take(&worker, &live).await {
                    eprintln!("shoal: the store took no snapshot: {error:#}");
                }
            }
        });
        Self(Mutex::new(Some(task)))
    }

    /// Stop the task, and say whether it ran.
    pub fn stop(&self) -> bool {
        let task = self.0.lock().unwrap().take();
        task.inspect(JoinHandle::abort).is_some()
    }
}

impl Drop for Snapshots {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Take a snapshot of `live`: build it off the store's thread, then insert
/// it through `worker` in one write, which replaces the older ones.
pub(super) async fn take(worker: &Worker, live: &Arc<Live>) -> Result<()> {
    if live.kinds().is_empty() {
        return Ok(());
    }
    let (state, tail) = (live.state(), live.tail());
    let built = tokio::task::spawn_blocking(move || crate::snapshots::build(&state))
        .await
        .context("build a snapshot")??;
    let taken = Taken {
        sequence: built.sequence,
        bytes: built.bytes(),
    };
    #[cfg(any(test, feature = "test-support"))]
    let checked = live.clone();
    let insert = move |db: &mut Connection| {
        let tx = db.transaction()?;
        let inserted = crate::snapshots::insert(&tx, &built)?;
        // The snapshot task only reports its errors, and the store's thread
        // catches panics, so only an abort fails the test.
        #[cfg(any(test, feature = "test-support"))]
        if inserted
            && let Err(error) =
                crate::state::checks::after_snapshot(&tx, &checked.state(), checked.kinds())
        {
            eprintln!("shoal: the snapshot fails its check: {error:#}");
            std::process::abort();
        }
        tx.commit()?;
        Ok(inserted)
    };
    let (inserted, _) = worker.run(Access::Write(Announce::Nothing), insert).await?;
    if inserted? {
        live.snapshot_taken(taken, tail);
    }
    Ok(())
}
