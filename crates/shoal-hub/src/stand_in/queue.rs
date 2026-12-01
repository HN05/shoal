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
