use futures_util::future::BoxFuture;
use shoal_agents::daemon::Attestations;
use shoal_daemon_base::{attestations::Attestable, callers::Caller};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::runs::{CommandKey, Configured};

use crate::daemon::Manager;

impl Attestations for Manager {
    fn attestable<'a>(
        &'a self,
        caller: &'a Caller,
        space: &'a SpaceId,
        command: &'a CommandKey,
        configured: Option<&'a Configured>,
    ) -> BoxFuture<'a, Option<Attestable>> {
        Box::pin(
            self.links
                .attestable(self, caller, space, command, configured),
        )
    }

    fn still_attests<'a>(&'a self, attestable: &'a Attestable) -> BoxFuture<'a, bool> {
        Box::pin(self.links.still_attests(self, attestable))
    }

    fn attest(&self, attestable: Attestable) -> BoxFuture<'_, ()> {
        Box::pin(self.links.attest(self, attestable))
    }
}
