//! The messages queued for the workspace's agents, which the fixture
//! records.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;

use super::Recorded;
use crate::daemon::Messages;

impl Messages for Recorded {
    fn message<'a>(
        &'a self,
        _id: &'a SpaceId,
        _kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        self.messages.lock().unwrap().push(message);
        Box::pin(async { Ok(()) })
    }
}
