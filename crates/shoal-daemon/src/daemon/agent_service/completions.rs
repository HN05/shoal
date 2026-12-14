//! What spaces record of their work: its completion, progress and
//! blockers.
use crate::daemon::Manager;
use crate::model::Completion;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Completions;
use shoal_ids::space_ids::SpaceId;

impl Completions for Manager {
    fn completion<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Completion>>> {
        Box::pin(self.spaces.completion(id))
    }

    fn reopen_for_resume<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(self.spaces.reopen_for_resume(self, id))
    }

    fn space_blocked<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.spaces.space_blocked(id))
    }
}
