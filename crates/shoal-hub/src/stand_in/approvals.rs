//! Approval requests that fail to read.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_protocol::{approvals::ApprovalRequest, space_names::SpaceSelector};

use crate::daemon::Approvals;

/// Every read of the approval requests fails with this error.
pub(super) struct Unreadable(pub String);

impl Approvals for Unreadable {
    fn approval_requests<'a>(
        &'a self,
        _: Option<&'a SpaceSelector>,
    ) -> BoxFuture<'a, Result<Vec<ApprovalRequest>>> {
        Box::pin(async { Err(anyhow::anyhow!("{}", self.0)) })
    }

    fn pass_over_offline<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Absent.pass_over_offline(request)
    }

    fn pass_to_user<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Absent.pass_to_user(request)
    }
}
