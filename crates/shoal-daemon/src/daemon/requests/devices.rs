//! The daemon's answers to [`DeviceMethod`] requests from callers other
//! than the gateway, and who may send them. The gateway's own come through
//! `gateway`.
use shoal_daemon_base::callers::reach::{Need, Reading};
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::Requester;
use shoal_protocol::{
    devices::{Keeping, Kept, Revocation, RevokedDevices},
    space_names::SpaceSelector,
};

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::{
    protocol::{Body, DeviceMethod},
    refusal::{Reason, Refusal},
};

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: DeviceMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        DeviceMethod::GatewayClient { .. }
        | DeviceMethod::ApproveClient { .. }
        | DeviceMethod::SignInDevice { .. }
        | DeviceMethod::RenewDevice { .. }
        | DeviceMethod::RenewConnection { .. } => {
            let message = "only the gateway, with the credential the daemon gave it, approves clients and signs devices in";
            return Err(Refusal::new(Reason::NotReady, message).into());
        }
        DeviceMethod::SignOutDevice => {
            let Some(device) = &caller.device else {
                let message = "only a device signs itself out";
                return Err(Refusal::new(Reason::NotReady, message).into());
            };
            let revocation = Revocation::Device(device.id.clone());
            Body::DevicesRevoked(revoke(manager, revocation).await?)
        }
        DeviceMethod::ListDevices => {
            let (kept, _) = manager.keep_devices(Keeping::List).await?;
            let Kept::Listed(clients) = kept else {
                anyhow::bail!("the records answered a listing with {kept:?}");
            };
            Body::Clients(clients)
        }
        DeviceMethod::RevokeDevices { revocation } => {
            Body::DevicesRevoked(revoke(manager, revocation).await?)
        }
    }))
}

/// Revoke what `revocation` names, where the records are.
pub(super) async fn revoke(manager: &Manager, revocation: Revocation) -> Result<RevokedDevices> {
    let (kept, _) = manager.keep_devices(Keeping::Revoke(revocation)).await?;
    let Kept::Revoked(revoked) = kept else {
        anyhow::bail!("the records answered a revocation with {kept:?}");
    };
    Ok(revoked)
}

impl Checked for DeviceMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::GatewayClient { .. }
            | Self::ApproveClient { .. }
            | Self::SignInDevice { .. }
            | Self::RenewDevice { .. }
            | Self::RenewConnection { .. }
            | Self::SignOutDevice
            | Self::ListDevices
            | Self::RevokeDevices { .. } => None,
        }
    }
}

impl Scoped for DeviceMethod {
    async fn scope(
        &mut self,
        _manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        match self {
            Self::ListDevices | Self::RevokeDevices { .. } if !caller.manages_hub() => {
                let message = "only the user lists and revokes the network's clients and devices";
                Err(Refusal::new(Reason::NotReady, message).into())
            }
            // The clients and devices belong to no space.
            Self::GatewayClient { .. }
            | Self::ApproveClient { .. }
            | Self::SignInDevice { .. }
            | Self::RenewDevice { .. }
            | Self::RenewConnection { .. }
            | Self::SignOutDevice
            | Self::ListDevices
            | Self::RevokeDevices { .. } => Ok(None),
        }
    }

    fn need(&self) -> Need {
        match self {
            DeviceMethod::GatewayClient { .. } | DeviceMethod::ListDevices => {
                Need::ReadControlled(Reading::Only)
            }
            DeviceMethod::ApproveClient { .. }
            | DeviceMethod::SignInDevice { .. }
            | DeviceMethod::RenewDevice { .. }
            | DeviceMethod::RenewConnection { .. }
            | DeviceMethod::SignOutDevice
            | DeviceMethod::RevokeDevices { .. } => Need::Control,
        }
    }
}
