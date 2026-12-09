//! Proposals that attach no file.
use futures_util::future::BoxFuture;
use shoal_protocol::approvals::ApprovalRequest;

use super::Recorded;
use crate::daemon::Proposals;

impl Proposals for Recorded {
    fn prune_proposal_files<'a>(&'a self, _denied: &'a ApprovalRequest) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}
