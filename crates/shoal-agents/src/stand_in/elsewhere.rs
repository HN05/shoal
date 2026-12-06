//! The other machines' spaces: those a test names have a space below them
//! that reports to them through another machine, or spaces here below them
//! through one. The machine reaches the others unless a test puts the hub
//! out of reach.
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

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
}
