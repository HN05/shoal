//! A machine whose spaces follow nothing.
use std::collections::HashSet;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

use crate::daemon::Links;

/// No space here awaits the activity of what it follows.
pub(super) struct FollowsNothing;

impl Links for FollowsNothing {
    fn awaiting_activity(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Box::pin(async { Ok(HashSet::new()) })
    }
}
