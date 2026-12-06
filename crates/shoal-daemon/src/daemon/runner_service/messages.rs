//! The messages a continuing trigger sends to the agents of the spaces it
//! started.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_runner::daemon::Messages;

use crate::daemon::{Manager, scope::Caller};

impl Messages for Manager {
    fn send_message<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let space = SpaceSelector::id(id);
            (self.coordination)
                .send_space_message(self, Caller::root(), &space, message, Vec::new())
                .await?;
            Ok(())
        })
    }
}
