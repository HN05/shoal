//! The conversions of the spaces a test records, none of which converts,
//! with the profile switches asked for.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::stops::HandoverHold;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::Recorded;
use crate::daemon::Conversions;

impl Conversions for Recorded {
    fn begin_converting_stop<'a>(&'a self, _: &'a SpaceId, _: bool) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn makes_worktree<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    fn hold_converting_agent<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn stop_converting_agent<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    fn ensure_takes_agents<'a>(&'a self, _: &'a SpaceSelector) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn hand_over_before_removal<'a>(
        &'a self,
        _: &'a SpaceId,
        _: HandoverHold,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn moves_agent<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    fn switch_profile<'a>(
        &'a self,
        id: &'a SpaceId,
        (agent, continues): (
            shoal_protocol::agent::Agent,
            shoal_core::agent_tiers::Continues,
        ),
        _: String,
    ) -> BoxFuture<'a, Result<()>> {
        (self.switched.lock().unwrap()).push((id.clone(), agent, continues));
        Box::pin(async { Ok(()) })
    }
}
