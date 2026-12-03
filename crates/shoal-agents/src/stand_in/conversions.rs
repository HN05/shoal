//! The conversions of the spaces a test records, none of which converts.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{Absent, stops::HandoverHold};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::Recorded;
use crate::daemon::Conversions;

impl Conversions for Recorded {
    fn stop_converting_agent<'a>(
        &'a self,
        _: &'a SpaceId,
        _: bool,
        _: HandoverHold,
    ) -> BoxFuture<'a, Result<bool>> {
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

    fn moves_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Absent.moves_agent(id)
    }
}
