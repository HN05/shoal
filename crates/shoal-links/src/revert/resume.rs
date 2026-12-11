use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::log;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Space;
use shoal_refs::BranchName;

use super::decide::Event;
use super::operation::{self, Revert, Stepped};
use super::record::RevertState;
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
        let created = created_workspace(daemon, &revert).await?;
        let restarted = (self.store)
            .write(move |tx| {
                let event = Event::Restarted {
                    created: created.as_ref(),
                };
                operation::change(tx, &revert, &event).map(|(_, s)| (revert, s))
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

/// The workspace on the branch of `revert` below the space it was opened
/// from, where a restart cut its creation off: the branch was free when
/// the revert began, so such a workspace is the one the creation made.
async fn created_workspace(daemon: &dyn Daemon, revert: &Revert) -> Result<Option<SpaceId>> {
    let (RevertState::Creating, Some(git)) = (revert.state, &revert.record.git) else {
        return Ok(None);
    };
    let branch = BranchName::from(git.name.as_str());
    let spaces = daemon.spaces();
    let Some(owner) = spaces.branch_owner(&revert.repository, &branch).await? else {
        return Ok(None);
    };
    let space = spaces.find_space(&owner).await?;
    let below = |space: &Space| {
        space
            .parent
            .as_ref()
            .is_some_and(|parent| parent.id == revert.record.from)
    };
    Ok(space.filter(below).map(|space| space.id))
}
