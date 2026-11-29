//! The gate agent, for the tests whose config sends no request to it.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::approvals::ApprovalRequest;

/// A gate no permission sends a request to, as under a config that sets
/// no permission to `gate`.
pub(crate) struct Ungated;

impl shoal_coordination::daemon::Gate for Ungated {
    fn give_gate<'a>(&'a self, _: &'a ApprovalRequest) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(Default::default()) })
    }
}
