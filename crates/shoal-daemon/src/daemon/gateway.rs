//! The requests the gateway makes or relays: who sends one, by the pass it
//! carries; the gateway's own requests; and the end of a device's
//! connection once the device is revoked, as `docs/design/devices.md` says.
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

/// Who sent a request, as its pass and scope token say.
pub(super) enum Sender {
    /// A space's process with its scope token, or the user's without one.
    Scoped,
    /// A device the gateway relays for.
    Device(Box<Device>),
    /// The gateway itself.
    Gateway,
}

/// A device whose request the gateway relays, with what ends its
/// connection.
pub(super) struct Device {
    pub(super) vouched: VouchedDevice,
    /// The revocations from before its token was checked.
    revocations: Revocations,
    /// The link to the hub the token was checked over, whose end this
    /// machine cannot hear a revocation past.
    link: Option<Arc<Calls>>,
    /// The connection under the gateway's key, open until its latest token
    /// expires.
    connection: OpenConnection,
}

/// Why a device's connection ended before its answer did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    Revoked,
    /// Its access token expired without a renewal.
    Expired,
    /// The link to the hub its token was checked over ended.
    Unheard,
}

impl Device {
    /// Wait until the device is revoked, its token expires, or this machine
    /// can no longer tell.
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

/// Who sent a request with the scope token `scope` and the gateway pass
/// `pass`: refused for a pass this daemon gave no gateway, a pass beside a
/// scope token, or a device's access token the records refuse.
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

/// The device `access` stands for, with when it expires and the link to the
/// hub it was checked over.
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

/// Run `answering`, which writes the answer to a request, while its
/// device stays, as [`while_present`] runs a handler: once the device
/// goes, the connection closes, and an answer that changes state, such as
/// a streamed import, finishes.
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

/// What closes a device's connection while its request is answered
/// elsewhere: the connection's socket, under a descriptor of its own.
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

/// The device whose end closes the connection of its request
/// `operation`: none for its own sign-out, which ends it, and which it
/// hears the answer to however the news of its end arrives.
pub(super) fn watched(device: Option<Box<Device>>, operation: &Operation) -> Option<Box<Device>> {
    let signs_out = matches!(operation, Operation::Device(DeviceMethod::SignOutDevice));
    device.filter(|_| !signs_out)
}

/// `device`, when there is one, with what closes `stream`, its
/// connection.
pub(super) fn presence<'a>(
    device: Option<&'a mut Device>,
    stream: &UnixStream,
) -> Result<Option<(&'a mut Device, Closer)>> {
    device
        .map(|device| Ok((device, Closer::of(stream)?)))
        .transpose()
}

/// `answering`, the answer to a request, unless its device goes first, as
/// `docs/design/devices.md` says under Callers. The connection then closes:
/// a request that only reads is cancelled, and one that changes state
/// finishes without its answer, as a hangup leaves it.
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

/// `answering`, unless `gone` comes first, which closes the connection with
/// `closer`, cancels `answering` when it `reads_only`, and lets it finish
/// unanswered otherwise.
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

/// Answer the gateway's own request `operation` on `stream`.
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

/// What the gateway's request `operation` answers with, refused for any
/// request but the gateway's own.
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

/// The refusal of a request with a gateway pass that only the machine's own
/// processes send, such as a hub link or a daemon's exit.
pub(super) fn only_operations() -> anyhow::Error {
    let message = "through the gateway, a device sends only the daemon's operations, never a hub link, a reattachment or an exit";
    Refusal::new(Reason::NotReady, message).into()
}

/// The refusal of a request the gateway makes for no device, but its own.
fn gateway_only() -> anyhow::Error {
    let message = "the gateway makes only its own requests, such as a sign-in, without a device's access token";
    Refusal::new(Reason::NotReady, message).into()
}

#[cfg(test)]
mod tests;
