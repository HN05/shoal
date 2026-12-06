//! The messages a test sends to spaces' agents.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::Messages;

impl Messages for Recorded {
    fn send_message<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, Result<()>> {
        self.messages.lock().unwrap().push((id.clone(), message));
        Box::pin(async { Ok(()) })
    }
}
