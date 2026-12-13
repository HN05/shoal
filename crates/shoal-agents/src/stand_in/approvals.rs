//! The approval requests, which no space the fixture records decides.
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_protocol::approvals::{ApprovalRequest, Released};

use super::Recorded;
use crate::daemon::Approvals;

impl Approvals for Recorded {
    fn pass_on_released<'a>(&'a self, _: &'a Released) -> BoxFuture<'a, ()> {
        self.observe_completion("pass on");
        Box::pin(async {})
    }

    fn notify_approval<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()> {
        Absent.notify_approval(request)
    }
}
