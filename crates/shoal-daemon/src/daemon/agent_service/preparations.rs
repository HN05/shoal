//! The preparations of workspaces that wait for what clears.
use crate::daemon::Manager;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Preparations;
use shoal_agents::queue::blockers::dependents::WaitingOnCompletion;
use shoal_spaces::spaces::done::completion_dependents;
use shoal_store::watches::{Changes, Interest};
use std::sync::Arc;

impl Preparations for Manager {
    fn interests(&self) -> Vec<Interest> {
        let mut interests = Vec::from(shoal_spaces::starts::waiting::inputs::interests());
        interests.push(completion_dependents::<WaitingOnCompletion>());
        interests
    }

    fn start_waiting_preparations(
        self: Arc<Self>,
        changes: Changes,
    ) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move {
            let daemon = self.daemon();
            (self.spaces)
                .start_waiting_preparations(&daemon, &changes)
                .await
        })
    }
}
