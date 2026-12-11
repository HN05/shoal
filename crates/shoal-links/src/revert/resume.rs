use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::log;

use super::decide::Event;
use super::operation::{self, Revert, Stepped};
use crate::{Links, daemon::Daemon};

impl Links {
    /// Resume each revert an earlier daemon run left unfinished, from the
    /// state it recorded, with a new worker that acts with the scope of
    /// the space that asked for it, in the daemon's environment. One that
    /// fails is logged, and the others go on.
    pub async fn resume_reverts(self: &Arc<Self>, daemon: &dyn Daemon) {
        let reverts = match operation::all(&self.store.state()) {
            Ok(reverts) => reverts,
            Err(error) => return log!("interrupted reverts not read: {error:#}"),
        };
        for revert in reverts.into_iter().filter(|revert| !revert.claimed) {
            let id = revert.id;
            if let Err(error) = self.resume_revert(daemon, revert).await {
                log!("revert {id} not resumed: {error:#}");
            }
        }
    }

    async fn resume_revert(self: &Arc<Self>, daemon: &dyn Daemon, revert: Revert) -> Result<()> {
        let restarted = (self.store)
            .write(move |tx| {
                operation::change(tx, &revert, &Event::Restarted).map(|(_, s)| (revert, s))
            })
            .await?;
        let (revert, stepped) = restarted;
        if let Stepped::Ended { .. } = stepped {
            self.followed(daemon, stepped).await;
            return Ok(());
        }
        let caller = Caller::of_space(revert.record.scope.clone());
        (self.run_revert_worker(revert.id, &revert.record.from, None, &caller))
            .await
            .map(drop)
    }
}
