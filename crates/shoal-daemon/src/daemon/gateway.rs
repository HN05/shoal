use std::{future::Future, sync::Arc};

use anyhow::{Result, ensure};
use shoal_devices::{OpenConnection, Revocations};
use shoal_hub::session::Calls;
use shoal_protocol::{
    devices::{AccessToken, CheckedAccess, GatewayPass, Keeping, Kept, VouchedDevice},
    protocol::{Body, DeviceMethod, Operation},
    scope_tokens::ScopeToken,
};
use tokio::net::UnixStream;

use super::{Manager, answer, log};
use crate::refusal::{Reason, Refusal};

pub(super) enum Sender {
    Scoped,
    Device(Box<Device>),
    Gateway,
}

pub(super) struct Device {
    pub(super) vouched: VouchedDevice,
    revocations: Revocations,
    /// Once this link ends, the machine cannot hear a revocation.
    link: Option<Arc<Calls>>,
    connection: OpenConnection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    Revoked,
    Expired,
    Unheard,
}

impl Device {
    async fn gone(&mut self, manager: &Manager) -> Ended {
        let link = async {
            match &self.link {
                Some(calls) => manager.hub.hub_link_ends(calls).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = self.revocations.of(&self.vouched.id) => Ended::Revoked,
            () = self.connection.expired() => Ended::Expired,
            () = link => Ended::Unheard,
        }
    }
}

pub(super) async fn sender(
    manager: &Manager,
    scope: Option<&ScopeToken>,
    pass: Option<&GatewayPass>,
) -> Result<Sender> {
    let Some(pass) = pass else {
        return Ok(Sender::Scoped);
    };
    ensure!(
        scope.is_none(),
        "a request carries a scope token or a gateway pass, never both"
    );
    if pass.credential != manager.gateway {
        let message = "the gateway's credential is not this daemon run's; restart the gateway";
        return Err(Refusal::new(Reason::NotReady, message).into());
    }
    let Some(device) = &pass.device else {
        return Ok(Sender::Gateway);
    };
    // Taken first, so no revocation slips between the check and the watch.
    let revocations = manager.devices.revocations();
    let (checked, link) = checked_access(manager, &device.access).await?;
    let connections = manager.devices.connections();
    let connection = connections.open(device.connection.clone(), &checked)?;
    Ok(Sender::Device(Box::new(Device {
        vouched: checked.device,
        revocations,
        link,
        connection,
    })))
}

async fn checked_access(
    manager: &Manager,
    access: &AccessToken,
) -> Result<(CheckedAccess, Option<Arc<Calls>>)> {
    let (kept, link) = manager.keep_devices(Keeping::Vouch(access.clone())).await?;
    let Kept::Vouched(checked) = kept else {
        anyhow::bail!("the records answered a check of a token with {kept:?}");
    };
    Ok((checked, link))
}

pub(super) async fn until_closed(
    manager: &Manager,
    present: Option<(&mut Device, Closer)>,
    reads_only: bool,
    answering: impl Future<Output = Result<()>>,
) -> Result<()> {
    // Boxed, so the layers that watch the device hold no copy of an answer
    // as large as a removal's.
    let answering = Box::pin(answering);
    let answering = async { Some(answering.await) };
    (while_present(manager, present, reads_only, answering).await).unwrap_or(Ok(()))
}

pub(super) struct Closer(std::os::unix::net::UnixStream);

impl Closer {
    pub(super) fn of(stream: &UnixStream) -> Result<Self> {
        let owned = std::os::fd::AsFd::as_fd(stream).try_clone_to_owned()?;
        Ok(Self(owned.into()))
    }

    fn close(&self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

/// None for the device's own sign-out, which ends the device and whose answer
/// it hears however the news of its end arrives.
pub(super) fn watched(device: Option<Box<Device>>, operation: &Operation) -> Option<Box<Device>> {
    let signs_out = matches!(operation, Operation::Device(DeviceMethod::SignOutDevice));
    device.filter(|_| !signs_out)
}

pub(super) fn presence<'a>(
    device: Option<&'a mut Device>,
    stream: &UnixStream,
) -> Result<Option<(&'a mut Device, Closer)>> {
    device
        .map(|device| Ok((device, Closer::of(stream)?)))
        .transpose()
}

pub(super) async fn while_present<T>(
    manager: &Manager,
    device: Option<(&mut Device, Closer)>,
    reads_only: bool,
    answering: impl Future<Output = Option<T>>,
) -> Option<T> {
    let answering = Box::pin(answering);
    let Some((device, closer)) = device else {
        return answering.await;
    };
    let id = device.vouched.id.clone();
    let gone = async {
        let ended = device.gone(manager).await;
        log!("closed a connection of device {id}: {}", ended.reason());
    };
    unless_gone(gone, &closer, reads_only, answering).await
}

async fn unless_gone<T>(
    gone: impl Future<Output = ()>,
    closer: &Closer,
    reads_only: bool,
    answering: impl Future<Output = Option<T>>,
) -> Option<T> {
    let mut answering = std::pin::pin!(answering);
    tokio::select! {
        biased;
        answered = &mut answering => answered,
        () = gone => {
            closer.close();
            if !reads_only {
                let _ = answering.await;
            }
            None
        }
    }
}

impl Ended {
    fn reason(self) -> &'static str {
        match self {
            Self::Revoked => "the device was revoked",
            Self::Expired => "its access token expired without a renewal",
            Self::Unheard => "the link to the hub its token was checked over ended",
        }
    }
}

pub(super) async fn answer(
    mut stream: UnixStream,
    manager: &Manager,
    request_id: u64,
    operation: Operation,
) -> Result<()> {
    let body = match own_request(manager, operation).await {
        Ok(body) => body,
        Err(error) => answer::failure(&error),
    };
    answer::reply(&mut stream, request_id, body).await
}

async fn own_request(manager: &Manager, operation: Operation) -> Result<Body> {
    let Operation::Device(method) = operation else {
        return Err(gateway_only());
    };
    let keeping = match method {
        DeviceMethod::GatewayClient { client } => Keeping::Client(client),
        DeviceMethod::ApproveClient { client, account } => Keeping::Approve { client, account },
        DeviceMethod::SignInDevice {
            client,
            account,
            name,
        } => Keeping::SignIn {
            client,
            account,
            name,
        },
        DeviceMethod::RenewDevice { renewal } => Keeping::Renew(renewal),
        DeviceMethod::RenewConnection { connection, access } => {
            let (checked, _) = checked_access(manager, &access).await?;
            manager.devices.connections().renew(&connection, &checked)?;
            return Ok(Body::Ok);
        }
        DeviceMethod::SignOutDevice
        | DeviceMethod::ListDevices
        | DeviceMethod::RevokeDevices { .. } => return Err(gateway_only()),
    };
    let (kept, _) = manager.keep_devices(keeping).await?;
    Ok(match kept {
        Kept::Client(client) => Body::GatewayClient(client),
        Kept::Approved(client) => Body::Client(client),
        Kept::Tokens(tokens) => Body::DeviceTokens(tokens),
        kept @ (Kept::Vouched(_) | Kept::Listed(_) | Kept::Revoked(_) | Kept::Refused { .. }) => {
            anyhow::bail!("the records answered the gateway's request with {kept:?}")
        }
    })
}

pub(super) fn only_operations() -> anyhow::Error {
    let message = "through the gateway, a device sends only the daemon's operations, never a hub link, a reattachment or an exit";
    Refusal::new(Reason::NotReady, message).into()
}

fn gateway_only() -> anyhow::Error {
    let message = "the gateway makes only its own requests, such as a sign-in, without a device's access token";
    Refusal::new(Reason::NotReady, message).into()
}

#[cfg(test)]
mod tests;
