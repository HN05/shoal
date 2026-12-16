use anyhow::Result;
use shoal_daemon_base::permitted_actions::Action;
use shoal_protocol::{
    approvals::{
        Reached,
        action::{ActionDecision, ActionProposal, ApprovalUse},
    },
    config::repo::Lifetime,
};

use super::Taken;
use crate::{
    Coordination,
    approvals::{
        ActionSpecification, ApprovalRequest, ApprovalRequestExt, Specification, Target, Undecided,
        request_action,
    },
    daemon::Daemon,
    scope::Caller,
};

impl Coordination {
    pub(super) async fn await_action_decision(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        action: Action,
        usage: ApprovalUse,
    ) -> Result<Taken> {
        let proposal = proposal(caller, action, usage);
        let decision = match &caller.vouched {
            Some(_) => daemon.relay().action_decision_elsewhere(proposal).await?,
            None => self.action_decision(daemon, proposal).await?,
        };
        match decision {
            ActionDecision::Approved => Ok(Taken::Approved),
            ActionDecision::Withheld(request) => Err(Undecided(request).into()),
        }
    }

    pub async fn action_decision(
        &self,
        daemon: &dyn Daemon,
        proposal: ActionProposal,
    ) -> Result<ActionDecision> {
        let takes = proposal.usage == ApprovalUse::Take;
        let request = action_request(proposal);
        let undecided = self
            .store
            .write(move |tx| request_action(tx, request, takes))
            .await?;
        if let Some(request) = undecided {
            self.notify_approval(daemon, &request).await;
            return Ok(ActionDecision::Withheld(Box::new(request)));
        }
        Ok(ActionDecision::Approved)
    }
}

fn proposal(caller: &Caller, action: Action, usage: ApprovalUse) -> ActionProposal {
    let (space, worktree) = match action.reached {
        Some(Reached::Space { space }) => (Some(space), None),
        Some(Reached::Worktree { worktree }) => (None, Some(worktree)),
        None => (None, None),
    };
    ActionProposal {
        requester: caller.space_id.clone(),
        key: action.key,
        specification: ActionSpecification {
            action: action.action,
            repository: action.repository,
            space,
            worktree,
            detail: action.detail,
        },
        usage,
    }
}

fn action_request(proposal: ActionProposal) -> ApprovalRequest {
    let reason = format!("its {} permission is \"propose\"", proposal.key);
    let name = proposal.specification.action.clone();
    ApprovalRequest::new(
        &proposal.requester,
        Target::Action(proposal.key),
        &name,
        Specification::Action(proposal.specification),
        Lifetime::Lease,
        Some(&reason),
    )
}
