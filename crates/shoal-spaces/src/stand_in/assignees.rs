//! The assignees Shoal adds for agents, for the tests that assign none.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Space;

use crate::daemon::{Assignees, Dropped};

/// Spaces whose agents Shoal assigns to no issue.
pub(crate) struct Unassigned;

impl Assignees for Unassigned {
    fn settle_agents(&self, _: &SpaceId) {}

    fn hand_over_assignees<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn release_assignees(&self, _: Vec<Dropped>) -> BoxFuture<'_, Vec<String>> {
        Box::pin(async { Default::default() })
    }

    fn settle_removed_agents<'a>(
        &'a self,
        _: &'a Space,
        _: &'a [ItemRef],
    ) -> BoxFuture<'a, Result<Vec<String>>> {
        Box::pin(async { Ok(Default::default()) })
    }
}
