use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Target};
use crate::devices::{AccessToken, ClientId, ConnectionKey, DeviceName, RenewalToken, Revocation};

/// The requests of clients and devices. The gateway alone makes those it
/// names as its own, with the credential the daemon gave it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceMethod {
    /// The gateway's: the client `client`, none until the user approves
    /// it. Answers with [`super::Body::GatewayClient`].
    GatewayClient { client: ClientId },
    /// The gateway's: record the client `client`, which the provider's
    /// user `account` approves at a sign-in. Answers with
    /// [`super::Body::Client`].
    ApproveClient { client: ClientId, account: String },
    /// The gateway's: sign a new device of the approved client `client` in
    /// as `account`, under the name its app gives it. Answers with
    /// [`super::Body::DeviceTokens`].
    SignInDevice {
        client: ClientId,
        account: String,
        name: DeviceName,
    },
    /// The gateway's: the next tokens of the device whose renewal token is
    /// `renewal`. A renewal token used twice revokes its device. Answers
    /// with [`super::Body::DeviceTokens`].
    RenewDevice { renewal: RenewalToken },
    /// The gateway's: keep the device's connection `connection` open until
    /// `access`, the device's renewed access token, expires. Answers with
    /// [`super::Body::Ok`].
    RenewConnection {
        connection: ConnectionKey,
        access: AccessToken,
    },
    /// A device's: revoke itself, as its app's sign-out does. Answers with
    /// [`super::Body::DevicesRevoked`].
    SignOutDevice,
    /// The clients, each with its devices. Answers with
    /// [`super::Body::Clients`].
    ListDevices,
    /// Revoke the devices `revocation` names, closing their connections.
    /// Answers with [`super::Body::DevicesRevoked`].
    RevokeDevices { revocation: Revocation },
}

impl DeviceMethod {
    /// Whether only the gateway makes it.
    pub fn gateway_only(&self) -> bool {
        match self {
            Self::GatewayClient { .. }
            | Self::ApproveClient { .. }
            | Self::SignInDevice { .. }
            | Self::RenewDevice { .. }
            | Self::RenewConnection { .. } => true,
            Self::SignOutDevice | Self::ListDevices | Self::RevokeDevices { .. } => false,
        }
    }

    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::GatewayClient { .. } | Self::ListDevices => true,
            Self::ApproveClient { .. }
            | Self::SignInDevice { .. }
            | Self::RenewDevice { .. }
            | Self::RenewConnection { .. }
            | Self::SignOutDevice
            | Self::RevokeDevices { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::GatewayClient { .. }
            | Self::ListDevices
            | Self::ApproveClient { .. }
            | Self::RenewConnection { .. } => true,
            Self::SignInDevice { .. }
            | Self::RenewDevice { .. }
            | Self::SignOutDevice
            | Self::RevokeDevices { .. } => false,
        }
    }

    /// The machine that keeps the records answers each, which the daemon
    /// reaches through the hub itself, so none is forwarded by a space.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::GatewayClient { .. }
            | Self::ApproveClient { .. }
            | Self::SignInDevice { .. }
            | Self::RenewDevice { .. }
            | Self::RenewConnection { .. }
            | Self::SignOutDevice
            | Self::ListDevices
            | Self::RevokeDevices { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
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
