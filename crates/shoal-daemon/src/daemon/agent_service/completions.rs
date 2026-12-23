//! What spaces record of their work: its completion, progress and
//! blockers.
use crate::daemon::Manager;
use crate::model::Completion;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::{Completions, Reopening};
use shoal_daemon_base::foreign_follow_ups::ForeignFollowUps;
use shoal_ids::space_ids::SpaceId;

impl Completions for Manager {
    fn completion<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Completion>>> {
        Box::pin(self.spaces.completion(id))
    }

    fn prepare_reopen<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Reopening>> {
        Box::pin(async move {
            let (claim, space) = self.spaces.prepare_reopen(self, id).await?;
            Ok(Reopening { claim, space })
        })
    }

    fn follow_up_reopen(&self, follow_ups: ForeignFollowUps) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            match follow_ups.into_inner::<shoal_spaces::follow_ups::FollowUps>() {
                Ok(follow_ups) => {
                    if let Err(error) = self.spaces.follow_up(self, follow_ups).await {
                        shoal_daemon_base::log!("reopened completion not followed up: {error:#}");
                    }
                }
                Err(other) => shoal_daemon_base::log!("the spaces cannot follow up {other:?}"),
            }
        })
    }

    fn space_blocked<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.spaces.space_blocked(id))
    }
}
