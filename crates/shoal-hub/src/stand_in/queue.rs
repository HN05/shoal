//! A queue with no room and nothing asked of it.
use std::collections::HashMap;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_schedule::placement::snapshot::{Capacity, Demand};

use crate::daemon::Queue;

/// The queue has no room and no repository asks anything of it.
pub(super) struct Idle;

impl Queue for Idle {
    fn queue_room(&self) -> BoxFuture<'_, Result<Capacity>> {
        Box::pin(async { Ok(Capacity::default()) })
    }

    fn repository_demand(&self) -> BoxFuture<'_, Result<HashMap<RepositoryId, Demand>>> {
        Box::pin(async { Ok(HashMap::new()) })
    }
}
