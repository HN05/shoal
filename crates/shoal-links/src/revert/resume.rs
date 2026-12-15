use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_daemon_base::log;
use shoal_ids::space_ids::SpaceId;

use super::operation::{self, Revert, Stepped};
use super::record::RevertState;
use crate::{Links, daemon::Daemon};

impl Links {
    /// Resume each revert an earlier daemon run left unfinished, from the
    /// state it recorded, with a new worker that acts with the scope of
    /// the space that asked for it, in the daemon's environment. One that
    /// fails is logged, and the others go on.
    pub async fn resume_reverts(self: &Arc<Self>, daemon: Arc<dyn Daemon>) {
        let reverts = match operation::all(&self.store.state()) {
            Ok(reverts) => reverts,
            Err(error) => return log!("interrupted reverts not read: {error:#}"),
        };
        for revert in reverts.into_iter().filter(|revert| !revert.claimed) {
            let id = revert.id;
            if let Err(error) = self.resume_revert(daemon.clone(), revert).await {
                log!("revert {id} not resumed: {error:#}");
            }
        }
    }

    /// Resume `revert` under a claim of this run, once its write re-reads
    /// it and finds it still unclaimed.
    async fn resume_revert(
        self: &Arc<Self>,
        daemon: Arc<dyn Daemon>,
        revert: Revert,
    ) -> Result<()> {
        let id = revert.id;
        let created = created_workspace(&*daemon, &revert).await?;
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [format!("revert:{id}")]);
        let restarted = (self.claims)
            .try_take_recorded(wanted, move |tx, claim| {
                operation::restart(tx, id, created.as_ref(), claim.into())
            })
            .await?;
        let Some((claim, (revert, stepped))) = restarted else {
            return Ok(());
        };
        if let Stepped::Ended { record, ending } = stepped {
            drop(claim);
            super::finish::ended(&*daemon, &record, ending, None).await;
            return Ok(());
        }
        let caller = Caller::of_space(revert.record.scope.clone());
        let from = &revert.record.from;
        (self.start_revert_worker(daemon, id, claim, from, (None, &caller)))
            .await
            .map(drop)
    }
}

pub(super) async fn created_workspace(
    daemon: &dyn Daemon,
    revert: &Revert,
) -> Result<Option<SpaceId>> {
    let (RevertState::Creating, Some(git)) = (revert.state, &revert.record.git) else {
        return Ok(None);
    };
    let found = daemon.spaces().find_space(&git.id).await?;
    Ok(found.map(|space| space.id))
}
