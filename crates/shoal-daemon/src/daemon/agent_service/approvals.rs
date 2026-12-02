//! The approval requests whose decider an agent's start or end changes.
use crate::daemon::Manager;
use crate::daemon::approvals::{ApprovalRequest, Released};
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Approvals;

impl Approvals for Manager {
    fn notify_approval<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()> {
        Box::pin(self.coordination.notify_approval(self, request))
    }

    fn pass_on_released<'a>(&'a self, released: &'a Released) -> BoxFuture<'a, ()> {
        Box::pin(self.coordination.pass_on_released(self, released))
    }
}
