//! The hub, through which the user walking away or pausing the machine hands
//! this machine's spaces over, and which a shutdown tells it goes dark.
use std::collections::HashSet;

use futures_util::future::BoxFuture;
use shoal_agents::daemon::Handovers;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::packages::{Handed, Handing, Leaving};
use tokio::time::Instant;

use crate::{daemon::Manager, model::Space};

impl Handovers for Manager {
    fn hands_over(&self, leaving: Leaving) -> BoxFuture<'_, bool> {
        Box::pin(self.hub.hands_over(self, leaving))
    }

    fn hand_over(
        &self,
        deadline: Instant,
        handing: Handing,
        leaving: Leaving,
    ) -> BoxFuture<'_, Vec<(Space, Handed)>> {
        Box::pin(async move {
            // A CI job's workspace belongs to this machine's runner.
            let jobs = self.runner.job_workspaces().await;
            let handing = (&handing, &jobs);
            let handed = self.hub.hand_over(self, deadline, handing, leaving).await;
            handed.unwrap_or_default()
        })
    }

    fn announce_shutdown(
        &self,
        deadline: Instant,
        gone: HashSet<SpaceId>,
        busy: HashSet<SpaceId>,
    ) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let spaces = (&gone, &busy);
            self.hub.announce_shutdown(self, deadline, spaces).await
        })
    }

    fn stay(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.hub.stay(self))
    }
}
