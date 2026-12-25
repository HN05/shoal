use anyhow::{Context, Result};
use shoal_ids::{member_ids::MemberId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    approvals::{
        ActionSpecification,
        action::{ActionDecision, ActionProposal},
    },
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
        let origin = match &proposal.specification.repository {
            Some(id) => crate::origins::repository_origin(daemon, id).await?,
            None => None,
        };
        let reply = if self.is_hub(daemon) {
            self.route_action_approval(daemon, proposal, origin).await?
        } else {
            self.through_hub(Call::ActionApproval { proposal, origin })
                .await?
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
        origin: Option<shoal_protocol::repository::OriginKey>,
    ) -> Result<Reply> {
        let owner = requester_machine(&self.store.state(), &proposal.requester)?;
        let machine = self.hub_machine(&owner).await?;
        let call = Call::ActionApproval { proposal, origin };
        if machine.hub {
            return self.answer_hub_call(daemon, call).await;
        }
        let calls = self
            .links
            .calls(&owner)
            .ok_or_else(|| super::offline(&machine))?;
        calls.call(call).await
    }

    pub(super) async fn answer_action_approval(
        &self,
        daemon: &dyn Daemon,
        mut proposal: ActionProposal,
        origin: Option<shoal_protocol::repository::OriginKey>,
    ) -> Result<Reply> {
        let local = match origin {
            Some(origin) => crate::origins::registered_by_origin(daemon, &origin).await?,
            None => None,
        };
        localize_repository(&mut proposal.specification, local);
        let decision = daemon.approvals().action_decision(proposal).await?;
        Ok(Reply::ActionDecision(decision))
    }
}

fn localize_repository(specification: &mut ActionSpecification, local: Option<RepositoryId>) {
    let Some(remote) = specification.repository.take() else {
        return;
    };
    if let Some(local) = local {
        specification.repository = Some(local);
        return;
    }
    let registration = format!("Remote repository {remote} has no local registration.");
    specification.detail = Some(match specification.detail.take() {
        Some(detail) => format!("{registration}\n{detail}"),
        None => registration,
    });
}

fn requester_machine(state: &State, requester: &SpaceId) -> Result<MemberId> {
    space_claims::claimant(state, requester)
        .or_else(|| records::holder(state, requester))
        .with_context(|| format!("the hub lists no requesting space {requester}"))
}

#[cfg(test)]
mod tests;
