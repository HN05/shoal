use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};
use shoal_protocol::{approvals::ApprovalRequest, space_names::SpaceSelector};

use crate::daemon::Approvals;

pub(super) struct Unreadable(pub String);

impl Approvals for Unreadable {
    fn action_decision(&self, proposal: ActionProposal) -> BoxFuture<'_, Result<ActionDecision>> {
        Absent.action_decision(proposal)
    }

    fn approval_requests<'a>(
        &'a self,
        _: Option<&'a SpaceSelector>,
    ) -> BoxFuture<'a, Result<Vec<ApprovalRequest>>> {
        Box::pin(async { Err(anyhow::anyhow!("{}", self.0)) })
    }

    fn pass_past_decider<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Absent.pass_past_decider(request)
    }
}

pub(super) struct NoApprovals;

impl Approvals for NoApprovals {
    fn action_decision(&self, proposal: ActionProposal) -> BoxFuture<'_, Result<ActionDecision>> {
        Absent.action_decision(proposal)
    }

    fn approval_requests<'a>(
        &'a self,
        _: Option<&'a SpaceSelector>,
    ) -> BoxFuture<'a, Result<Vec<ApprovalRequest>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn pass_past_decider<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Absent.pass_past_decider(request)
    }
}
