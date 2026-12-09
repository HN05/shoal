//! Approving a request records it as approved, unless approvals fail.
use std::sync::atomic::Ordering;

use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_protocol::approvals::{ApprovalRequest, DecisionStatus};

use super::Recorded;
use crate::daemon::Approvals;

impl Approvals for Recorded {
    fn approve<'a>(&'a self, allowed: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if self.approve_fails.load(Ordering::SeqCst) {
                bail!("the push cannot run");
            }
            (self.requests).change(&allowed.key, |request| {
                request.status = DecisionStatus::Approved;
                Ok(())
            })?;
            Ok(())
        })
    }

    fn announce<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()> {
        self.announced.lock().unwrap().push(request.key.clone());
        self.requests.changed();
        Box::pin(async {})
    }
}
