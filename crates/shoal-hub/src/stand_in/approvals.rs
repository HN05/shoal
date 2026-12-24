use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};
use shoal_protocol::hub::notices::HandBack;

use crate::daemon::Approvals;

pub(super) struct NoApprovals;

impl Approvals for NoApprovals {
    fn action_decision(&self, proposal: ActionProposal) -> BoxFuture<'_, Result<ActionDecision>> {
        Absent.action_decision(proposal)
    }

    fn pass_past_decider<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Absent.pass_past_decider(request)
    }

    fn pass_past_removed_decider<'a>(
        &'a self,
        request: &'a ApprovalRequest,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.pass_past_removed_decider(request)
    }

    fn hand_back_refused(&self, refused: HandBack) -> BoxFuture<'_, Result<()>> {
        Absent.hand_back_refused(refused)
    }
}

/// Approvals that record each request given back, or fail as a store
/// failure would while `failing`.
#[derive(Clone, Default)]
pub(crate) struct HandingBack {
    pub(crate) handed: Arc<Mutex<Vec<HandBack>>>,
    pub(crate) failing: Arc<Mutex<bool>>,
}

impl Approvals for HandingBack {
    fn action_decision(&self, proposal: ActionProposal) -> BoxFuture<'_, Result<ActionDecision>> {
        Absent.action_decision(proposal)
    }

    fn pass_past_decider<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Absent.pass_past_decider(request)
    }

    fn pass_past_removed_decider<'a>(
        &'a self,
        request: &'a ApprovalRequest,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.pass_past_removed_decider(request)
    }

    fn hand_back_refused(&self, refused: HandBack) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            if *self.failing.lock().unwrap() {
                bail!("the store refused the write");
            }
            self.handed.lock().unwrap().push(refused);
            Ok(())
        })
    }
}
