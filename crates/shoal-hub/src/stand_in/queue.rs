//! A queue with no room and nothing asked of it.
use std::collections::HashMap;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::placement::snapshot::{Capacity, Demand};

use crate::daemon::{PooledStart, Queue};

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

    fn wake_admission(&self) {}

    fn start_now<'a>(&'a self, entry: &'a QueueEntryId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { anyhow::bail!("the queue holds no entry {entry}") })
    }

    fn start_won<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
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

    fn wake_admission(&self) {}

    fn start_now<'a>(&'a self, entry: &'a QueueEntryId) -> BoxFuture<'a, Result<()>> {
        Idle.start_now(entry)
    }

    fn start_won<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Idle.start_won(space)
    }
}
