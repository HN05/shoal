use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::approvals::ApprovalRequest;

pub(crate) struct Ungated;

impl shoal_coordination::daemon::Gate for Ungated {
    fn give_gate<'a>(&'a self, _: &'a ApprovalRequest) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(Default::default()) })
    }
}
