use anyhow::Result;
use shoal_protocol::{
    devices::{
        AccessToken, Client, ClientDevices, ClientId, ConnectionKey, DeviceName, DeviceTokens,
        RenewalToken, Revocation, RevokedDevices,
    },
    protocol::{self, DeviceMethod, Request},
};
use tokio::net::UnixStream;

use crate::connection::{Daemon, request};

/// Every client that reaches Shoal through a gateway, with its devices.
pub async fn list(daemon: &impl Daemon) -> Result<Vec<ClientDevices>> {
    request(daemon, DeviceMethod::ListDevices).await
}

/// Revoke the devices `revocation` names.
pub async fn revoke(daemon: &impl Daemon, revocation: Revocation) -> Result<RevokedDevices> {
    request(daemon, DeviceMethod::RevokeDevices { revocation }).await
}

/// The gateway's: the client `client`, none until the user approves it.
pub async fn client(daemon: &impl Daemon, client: ClientId) -> Result<Option<Client>> {
    request(daemon, DeviceMethod::GatewayClient { client }).await
}

/// The gateway's: record the client `client`, which `account` approves.
pub async fn approve(daemon: &impl Daemon, client: ClientId, account: String) -> Result<Client> {
    request(daemon, DeviceMethod::ApproveClient { client, account }).await
}

/// The gateway's: sign a new device of `client` in as `account`.
pub async fn sign_in(
    daemon: &impl Daemon,
    client: ClientId,
    account: String,
    name: DeviceName,
) -> Result<DeviceTokens> {
    let method = DeviceMethod::SignInDevice {
        client,
        account,
        name,
    };
    request(daemon, method).await
}

/// The gateway's: the next tokens of the device whose renewal token is
/// `renewal`.
pub async fn renew(daemon: &impl Daemon, renewal: RenewalToken) -> Result<DeviceTokens> {
    request(daemon, DeviceMethod::RenewDevice { renewal }).await
}

/// The gateway's: keep its connection `connection` open until `access`
/// expires.
pub async fn renew_connection(
    daemon: &impl Daemon,
    connection: ConnectionKey,
    access: AccessToken,
) -> Result<()> {
    request(daemon, DeviceMethod::RenewConnection { connection, access }).await
}

/// The connection that carries `relayed`, a device's request the gateway
/// passes on as it came but for its pass, for the gateway to pass on the
/// rest of the connection both ways.
pub async fn open_relayed(daemon: &impl Daemon, relayed: &Request) -> Result<UnixStream> {
    let mut stream = crate::connection::connect(daemon.paths()).await?;
    protocol::write(&mut stream, relayed).await?;
    Ok(stream)
}
