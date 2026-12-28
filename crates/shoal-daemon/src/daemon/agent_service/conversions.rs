//! The conversions that hand a space's agent over to its new place.
use crate::daemon::Manager;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Conversions;
use shoal_daemon_base::stops::HandoverHold;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

impl Conversions for Manager {
    fn begin_converting_stop<'a>(
        &'a self,
        id: &'a SpaceId,
        holds: bool,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.begin_converting_stop(self, id, holds))
    }

    fn makes_worktree<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.spaces.makes_converted_worktree(id))
    }

    fn hold_converting_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.hold_converting_agent(id))
    }

    fn stop_converting_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.spaces.stop_converting_agent(self, id))
    }

    fn ensure_takes_agents<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.ensure_takes_agents(selector))
    }

    fn hand_over_before_removal<'a>(
        &'a self,
        id: &'a SpaceId,
        handovers: HandoverHold,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.hand_over_before_removal(self, id, handovers))
    }

    fn moves_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.spaces.moves_agent(id))
    }

    fn switch_profile<'a>(
        &'a self,
        id: &'a SpaceId,
        to: (
            shoal_protocol::agent::Agent,
            shoal_core::agent_tiers::Continues,
        ),
        note: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.switch_profile(self, id, to, note))
    }
}
