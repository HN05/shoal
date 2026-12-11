//! The messages queued for agents, of which no space has any.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::{Alert, Unread};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Space;

use super::StandIn;
use crate::daemon::Messages;

impl Messages for StandIn {
    fn unread_messages<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Unread>> {
        Box::pin(async { Ok(Unread::default()) })
    }

    fn deliverable_messages<'a>(&'a self, _: &'a Space) -> BoxFuture<'a, Result<Vec<Alert>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn settled_messages<'a>(
        &'a self,
        _: &'a Space,
        messages: Vec<Alert>,
    ) -> BoxFuture<'a, Result<Vec<Alert>>> {
        Box::pin(async { Ok(messages) })
    }
}
