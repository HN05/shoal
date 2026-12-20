use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};

use crate::daemon::Approvals;

pub(super) struct NoApprovals;

impl Approvals for NoApprovals {
    fn action_decision(&self, proposal: ActionProposal) -> BoxFuture<'_, Result<ActionDecision>> {
        Absent.action_decision(proposal)
    }

    fn pass_past_decider<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Absent.pass_past_decider(request)
    }
}
