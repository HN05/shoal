//! The daemon's answers to [`HubMethod`] requests, and who may send them.
use shoal_daemon_base::callers::Requester;
use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_daemon_base::permitted_actions::Action;
use std::sync::Arc;

use anyhow::Result;
use shoal_protocol::{
    devices::{Keeping, Kept},
    hub::NetworkRevoked,
    space_names::SpaceSelector,
};
use tokio::net::UnixStream;

use super::super::{
    Manager,
    answer::{self, Answer, OperationGuard},
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::{
    config::permissions::PermissionKey,
    protocol::{self, Body, HubMethod, Response},
    refusal::{Reason, Refusal},
};

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: HubMethod,
    caller: &Caller,
) -> Result<Answer> {
    authorize(manager, &method, caller).await?;
    Ok(Answer::Body(match method {
        HubMethod::PairHub => Body::Pairing(manager.hub.hub_pairing(&**manager).await?),
        HubMethod::JoinHub { via, name } => {
            Body::Membership(manager.hub.join_hub(&**manager, via, name).await?)
        }
        HubMethod::LeaveHub => Body::LeftHub(manager.hub.leave_hub().await?),
        HubMethod::UpdateHub { version } => {
            Body::Updating(manager.hub.update_through_hub(&**manager, version).await?)
        }
        HubMethod::HubMembers => Body::HubOverview(manager.hub.hub_overview(&**manager).await?),
        HubMethod::Revoke { target } => Body::NetworkRevoked(revoke(manager, target).await?),
        HubMethod::RenameHubMember { member, name } => Body::HubRenamed(
            manager
                .hub
                .rename_hub_member(&**manager, member, name)
                .await?,
        ),
        HubMethod::ServePlacement => {
            let registration = manager.hub.serve_placement(&**manager)?;
            let manager = manager.clone();
            return Ok(Answer::connection(move |stream, request_id, guard| {
                serve_placement(manager, stream, request_id, registration, guard)
            }));
        }
        HubMethod::AnswerPlacement { number, placement } => {
            manager.hub.answer_placement(number, placement)?;
            Body::Ok
        }
    }))
}

/// Send the placer `registration` on `stream` each start the hub asks it to
/// place, once it heard that it registered, until it hangs up or a later
/// registration takes over; a daemon update that quiesces operations
/// closes the connection, and the placer registers with its replacement.
async fn serve_placement(
    manager: Arc<Manager>,
    mut stream: UnixStream,
    request_id: u64,
    mut registration: shoal_hub::Registration,
    startup: OperationGuard,
) -> Result<()> {
    protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await?;
    drop(startup);
    let (mut reader, mut writer) = stream.split();
    loop {
        tokio::select! {
            asked = registration.asked.recv() => {
                let Some(asked) = asked else {
                    return Ok(());
                };
                let Some(_operation) = manager.gates.try_operation() else {
                    return Ok(());
                };
                let response = Response::new(request_id, Body::PlacementAsked(asked));
                answer::write_frames(&mut writer, response).await?;
            }
            // The placer answers on connections of their own.
            () = answer::hangup(&mut reader) => return Ok(()),
        }
    }
}

/// Revoke what `target` names: a device or client the records hold, else
/// a machine.
async fn revoke(manager: &Manager, target: String) -> Result<NetworkRevoked> {
    let Kept::Listed(clients) = manager.keep_devices(Keeping::List).await?.0 else {
        anyhow::bail!("the records answered a listing with another answer");
    };
    Ok(match shoal_devices::named(&clients, &target) {
        Some(revocation) => {
            NetworkRevoked::Devices(super::devices::revoke(manager, revocation).await?)
        }
        None => {
            let revoked = manager.hub.revoke_hub_member(manager, target).await?;
            NetworkRevoked::Machine(Box::new(revoked))
        }
    })
}

/// Refuse `caller` what `method` does that its space may not.
async fn authorize(manager: &Manager, method: &HubMethod, caller: &Caller) -> Result<()> {
    match method {
        HubMethod::HubMembers => Ok(()),
        HubMethod::UpdateHub { .. } => {
            let action = Action::new(PermissionKey::Daemon, "shoal update");
            manager.coordination.authorize_action(manager, caller, action).await
        }
        _ if caller.manages_hub() => Ok(()),
        HubMethod::ServePlacement | HubMethod::AnswerPlacement { .. } => Err(Refusal::new(
            Reason::NotReady,
            "only an unscoped client, such as an app's server, registers as the placer and answers for it",
        )
        .into()),
        HubMethod::PairHub
        | HubMethod::JoinHub { .. }
        | HubMethod::LeaveHub
        | HubMethod::Revoke { .. }
        | HubMethod::RenameHubMember { .. } => Err(Refusal::new(
            Reason::NotReady,
            "only the user's own terminal pairs, joins, leaves, revokes and renames the network's machines",
        )
        .into()),
    }
}

impl Checked for HubMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::PairHub
            | Self::JoinHub { .. }
            | Self::LeaveHub
            | Self::HubMembers
            | Self::UpdateHub { .. }
            | Self::Revoke { .. }
            | Self::RenameHubMember { .. }
            | Self::ServePlacement
            | Self::AnswerPlacement { .. } => None,
        }
    }
}

impl Scoped for HubMethod {
    async fn scope(
        &mut self,
        _manager: &Manager,
        _caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        // The hub's machines belong to no space.
        Ok(None)
    }

    fn need(&self) -> Need {
        match self {
            HubMethod::HubMembers => Need::ReadControlled(Reading::Only),
            HubMethod::PairHub
            | HubMethod::JoinHub { .. }
            | HubMethod::LeaveHub
            | HubMethod::UpdateHub { .. }
            | HubMethod::Revoke { .. }
            | HubMethod::RenameHubMember { .. }
            | HubMethod::ServePlacement
            | HubMethod::AnswerPlacement { .. } => Need::Control,
        }
    }
}

#[cfg(test)]
mod tests;
