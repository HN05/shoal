//! The checkpoints spaces keep.
use crate::daemon::Manager;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Checkpoints;
use shoal_ids::space_ids::SpaceId;

impl Checkpoints for Manager {
    fn checkpoint_before_resume<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(self.spaces.checkpoint_before_resume(self, id))
    }

    fn checkpoint_after_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(self.spaces.checkpoint_after_agent(self, id))
    }
}
