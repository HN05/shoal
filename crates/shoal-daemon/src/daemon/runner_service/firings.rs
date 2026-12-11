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

/// The space of the launch from `firing`, wherever it is. A launch this
/// machine holds is found while the pool cannot answer; a miss then fails
/// with the pool's error.
pub(super) async fn launch_of(
    holders: &impl LaunchHolders,
    firing: &FiringId,
) -> Result<Option<SpaceId>> {
    // A launch reaches the next holder before the one before lets it go, so
    // asking in that order finds one that moves while the lookup runs.
    let pooled = holders.pooled(firing).await;
    if let Ok(Some(space)) = pooled {
        return Ok(Some(space));
    }
    match holders.local(firing).await? {
        Some(space) => Ok(Some(space)),
        None => pooled,
    }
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
            let preparation = self.spaces.firing_preparation(firing);
            Ok(preparation.or_else(|| self.agents.firing_launch(firing)))
        })
    }
}

#[cfg(test)]
mod tests;
