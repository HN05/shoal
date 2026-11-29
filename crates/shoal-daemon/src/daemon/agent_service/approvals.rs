//! The approval requests whose decider an agent's start or end changes.
use crate::daemon::Manager;
use crate::daemon::approvals::ApprovalRequest;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Approvals;

impl Approvals for Manager {
    fn notify_approval<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()> {
        Box::pin(self.coordination.notify_approval(self, request))
    }

    fn ask_user_about<'a>(&'a self, requests: &'a [ApprovalRequest]) -> BoxFuture<'a, ()> {
        Box::pin(self.coordination.ask_user_about(self, requests))
    }
}
