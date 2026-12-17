use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::approvals::ApprovalRequest;

use crate::daemon::Gate;

pub(crate) struct Ungated;

impl Gate for Ungated {
    fn give_gate<'a>(&'a self, _: &'a ApprovalRequest) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }
}
