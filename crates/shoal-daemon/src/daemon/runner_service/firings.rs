use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::{firing_ids::FiringId, space_ids::SpaceId};

use crate::daemon::Manager;

/// The places that hold a firing's launch, each answering with the space
/// the launch from a firing started or waits in.
pub(super) trait LaunchHolders {
    /// The hub's pool, which holds a launch until the machine that claims
    /// it confirms that it recorded it.
    fn pooled<'a>(&'a self, firing: &'a FiringId) -> BoxFuture<'a, Result<Option<SpaceId>>>;

    /// This machine's waiting preparations and agent queue, with the
    /// launches it started.
    fn local<'a>(&'a self, firing: &'a FiringId) -> BoxFuture<'a, Result<Option<SpaceId>>>;
}

/// The space of the launch from `firing`, wherever it is.
pub(super) async fn launch_of(
    holders: &impl LaunchHolders,
    firing: &FiringId,
) -> Result<Option<SpaceId>> {
    // A launch reaches the next holder before the one before lets it go, so
    // asking in that order finds one that moves while the lookup runs.
    if let Some(space) = holders.pooled(firing).await? {
        return Ok(Some(space));
    }
    holders.local(firing).await
}

impl LaunchHolders for Manager {
    fn pooled<'a>(&'a self, firing: &'a FiringId) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Box::pin(async move {
            let pooled = self.hub.pool_entries(self).await?;
            Ok((pooled.into_iter())
                .find(|entry| entry.task.firing() == Some(firing))
                .map(|entry| entry.task.space))
        })
    }

    fn local<'a>(&'a self, firing: &'a FiringId) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Box::pin(async move {
            if let Some(space) = self.spaces.firing_preparation(firing) {
                return Ok(Some(space));
            }
            self.agents.firing_launch(firing).await
        })
    }
}

#[cfg(test)]
mod tests;
