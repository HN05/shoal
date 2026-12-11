use anyhow::Result;
use shoal_protocol::{
    devices::{ClientDevices, Revocation, RevokedDevices},
    protocol::DeviceMethod,
};

use crate::connection::{Daemon, request};

/// Every client that reaches Shoal through a gateway, with its devices.
pub async fn list(daemon: &impl Daemon) -> Result<Vec<ClientDevices>> {
    request(daemon, DeviceMethod::ListDevices).await
}

/// Revoke the devices `revocation` names.
pub async fn revoke(daemon: &impl Daemon, revocation: Revocation) -> Result<RevokedDevices> {
    request(daemon, DeviceMethod::RevokeDevices { revocation }).await
}
