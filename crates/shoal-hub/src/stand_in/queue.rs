//! A queue with no room and nothing asked of it.
use std::collections::HashMap;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_schedule::placement::snapshot::{Capacity, Demand};

use crate::{
    daemon::{PooledStart, Queue},
    time::UnixTime,
};

/// The queue has no room and no repository asks anything of it.
pub(super) struct Idle;

impl Queue for Idle {
    fn queue_room(&self) -> BoxFuture<'_, Result<Capacity>> {
        Box::pin(async { Ok(Capacity::default()) })
    }

    fn repository_demand(&self) -> BoxFuture<'_, Result<HashMap<RepositoryId, Demand>>> {
        Box::pin(async { Ok(HashMap::new()) })
    }

    fn pooled_start<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Option<PooledStart>>> {
        Box::pin(async { Ok(None) })
    }

    fn release_placement<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn hold_placement<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(true) })
    }

    fn repository_has_room<'a>(&'a self, _: Option<&'a str>) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(true) })
    }

    fn placeholders(&self) -> BoxFuture<'_, Result<Vec<(SpaceId, UnixTime)>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// The [`Idle`] queue, counting how often the machine reads its room, once
/// per measurement of its capacity.
pub(super) struct Measured(pub tokio::sync::watch::Sender<usize>);

impl Queue for Measured {
    fn queue_room(&self) -> BoxFuture<'_, Result<Capacity>> {
        self.0.send_modify(|measured| *measured += 1);
        Idle.queue_room()
    }

    fn repository_demand(&self) -> BoxFuture<'_, Result<HashMap<RepositoryId, Demand>>> {
        Idle.repository_demand()
    }

    fn pooled_start<'a>(
        &'a self,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<PooledStart>>> {
        Box::pin(async move { Idle.pooled_start(space).await })
    }

    fn release_placement<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { Idle.release_placement(space).await })
    }

    fn hold_placement<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move { Idle.hold_placement(space).await })
    }

    fn repository_has_room<'a>(&'a self, origin: Option<&'a str>) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move { Idle.repository_has_room(origin).await })
    }

    fn placeholders(&self) -> BoxFuture<'_, Result<Vec<(SpaceId, UnixTime)>>> {
        Idle.placeholders()
    }
}
