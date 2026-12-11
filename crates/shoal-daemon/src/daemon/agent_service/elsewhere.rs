//! The other machines' spaces, as the hub lists them.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Elsewhere;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::directory::Listed;

use crate::daemon::Manager;

impl Elsewhere for Manager {
    fn awaits_below_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(self.hub.awaits_below_elsewhere(self, id))
    }

    fn reached_through_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(self.hub.reached_through_elsewhere(self, id))
    }

    fn reaches_other_machines(&self) -> bool {
        self.hub.reaches_other_machines(self)
    }

    fn spaces_elsewhere(&self) -> BoxFuture<'_, Result<Option<Vec<Listed>>>> {
        Box::pin(self.hub.spaces_away(self))
    }
}
