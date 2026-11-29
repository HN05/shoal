//! The approval requests announced, which the fixture records.
use futures_util::future::BoxFuture;
use shoal_protocol::approvals::ApprovalRequest;

use super::Recorded;
use crate::daemon::Approvals;

impl Approvals for Recorded {
    fn announce<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()> {
        self.announced.lock().unwrap().push(request.clone());
        Box::pin(async {})
    }
}
