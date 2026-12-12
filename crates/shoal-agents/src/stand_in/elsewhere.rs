//! The other machines' spaces: those a test names have a space below them
//! that reports to them through another machine, or spaces here below them
//! through one, and those a test lists in the hub's directory. The machine
//! reaches the others unless a test puts the hub out of reach.
use anyhow::{Result, anyhow};
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::directory::{Listed, SpacesAway};

use super::Recorded;
use crate::daemon::Elsewhere;

impl Elsewhere for Recorded {
    fn awaits_below_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        let awaits = self.awaiting_elsewhere.lock().unwrap().contains(id);
        Box::pin(async move { awaits })
    }

    fn reached_through_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        let reached = self.reached_elsewhere.lock().unwrap();
        let reached = reached.get(id).cloned().unwrap_or_default();
        Box::pin(async move { reached })
    }

    fn reaches_other_machines(&self) -> bool {
        !self
            .hub_out_of_reach
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    fn spaces_elsewhere(&self) -> BoxFuture<'_, Result<Option<SpacesAway>>> {
        let listed = match self.reaches_other_machines() {
            true => Ok(self.spaces_away.lock().unwrap().clone()),
            false => Err(anyhow!("the hub cannot be reached")),
        };
        Box::pin(async move { listed })
    }

    fn done_elsewhere<'a>(&'a self, listed: &'a Listed) -> BoxFuture<'a, Result<bool>> {
        let moved = self
            .moved_past_done
            .lock()
            .unwrap()
            .contains(&listed.space.id);
        Box::pin(async move { Ok(!moved) })
    }
}
