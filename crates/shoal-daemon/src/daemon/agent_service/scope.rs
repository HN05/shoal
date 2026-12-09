//! The spaces and queue entries a caller's scope reaches.
use crate::daemon::Manager;
use crate::daemon::scope::Caller;
use crate::model::QueueEntry;
use crate::model::Space;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Scope;
use shoal_daemon_base::callers::reach::Question;
use shoal_protocol::space_names::SpaceSelector;

impl Scope for Manager {
    fn visible_spaces<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Space>>> {
        Box::pin(
            self.coordination
                .visible_spaces(self, caller, Question::Control),
        )
    }

    fn workspace_below<'a>(
        &'a self,
        caller: &'a Caller,
        space: &'a mut SpaceSelector,
        refusal: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.coordination
                .workspace_below(self, caller, space, refusal)
                .await?;
            Ok(())
        })
    }

    fn reachable_queue<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<QueueEntry>>> {
        Box::pin(self.coordination.reachable_queue(self, caller))
    }
}
