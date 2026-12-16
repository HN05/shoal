use anyhow::{Context, Result};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    approvals::action::{ActionDecision, ActionProposal},
    hub::link::{Call, Reply},
};

use shoal_store::State;

use crate::{
    Hub,
    daemon::Daemon,
    directory::{records, space_claims},
    session::unexpected,
};

impl Hub {
    pub async fn action_decision_elsewhere(
        &self,
        daemon: &dyn Daemon,
        proposal: ActionProposal,
    ) -> Result<ActionDecision> {
        let reply = if self.is_hub(daemon) {
            self.route_action_approval(daemon, proposal).await?
        } else {
            self.through_hub(Call::ActionApproval { proposal }).await?
        };
        match reply {
            Reply::ActionDecision(decision) => Ok(decision),
            reply => Err(unexpected(reply)),
        }
    }

    pub(crate) async fn route_action_approval(
        &self,
        daemon: &dyn Daemon,
        proposal: ActionProposal,
    ) -> Result<Reply> {
        let owner = requester_machine(&self.store.state(), &proposal.requester)?;
        let machine = self.hub_machine(&owner).await?;
        let call = Call::ActionApproval { proposal };
        if machine.hub {
            return self.answer_hub_call(daemon, call).await;
        }
        let calls = self
            .links
            .calls(&owner)
            .ok_or_else(|| super::offline(&machine))?;
        calls.call(call).await
    }
}

fn requester_machine(state: &State, requester: &SpaceId) -> Result<MemberId> {
    space_claims::claimant(state, requester)
        .or_else(|| records::holder(state, requester))
        .with_context(|| format!("the hub lists no requesting space {requester}"))
}

#[cfg(test)]
mod tests;
