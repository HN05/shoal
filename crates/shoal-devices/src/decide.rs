//! The subsystem's decisions, each a pure function over what its operation
//! read, the request and the time it runs at.
use anyhow::Result;
use shoal_core::refusal::{Reason, Refusal};
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::{
    devices::{
        ACCESS_LIFETIME, ClientDevices, ClientId, DEVICE_LIFETIME, DeviceGrant, DeviceName,
        DeviceTokens, Revocation, VouchedDevice,
    },
    time::UnixTime,
};

use crate::{
    records::{StoredAccess, StoredClient, StoredDevice, StoredRenewal},
    tokens::{Fresh, Renewal, TokenHash},
};

/// What approving a client finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Approval {
    /// The client, which the approval records.
    New(StoredClient),
    /// The client as an earlier approval recorded it.
    Recorded(StoredClient),
}

/// The approval of the client `id` by `account` at `now`, where `recorded`
/// is what the store holds of it.
pub(crate) fn approval(
    recorded: Option<&StoredClient>,
    id: ClientId,
    account: String,
    now: UnixTime,
) -> Approval {
    match recorded {
        Some(recorded) => Approval::Recorded(recorded.clone()),
        None => Approval::New(StoredClient {
            id,
            approved_by: account,
            approved_at: now,
        }),
    }
}

/// A device's sign-in: its client, the account it signs in as and the name
/// its app gives it.
#[derive(Debug, Clone)]
pub(crate) struct SignIn {
    pub(crate) client: ClientId,
    pub(crate) account: String,
    pub(crate) name: DeviceName,
}

/// What a sign-in or a renewal records, and the tokens it gives the device.
#[derive(Debug, Clone)]
pub(crate) struct Issued {
    pub(crate) device: StoredDevice,
    pub(crate) access: StoredAccess,
    pub(crate) tokens: DeviceTokens,
}

/// The new device `sign_in` makes from `fresh` at `now`, refused while its
/// client, `client`, is not recorded.
pub(crate) fn sign_in(
    client: Option<&StoredClient>,
    sign_in: SignIn,
    fresh: &Fresh,
    now: UnixTime,
) -> Result<Issued> {
    if client.is_none() {
        let message = format!(
            "the client {} is not approved; its sign-in asks the user first",
            sign_in.client
        );
        return Err(Refusal::new(Reason::NotFound, message).into());
    }
    let device = StoredDevice {
        id: fresh.device.clone(),
        client: sign_in.client,
        account: sign_in.account,
        grant: DeviceGrant::User,
        name: sign_in.name,
        signed_in_at: now,
        last_used: now,
        renewal: StoredRenewal {
            generation: 0,
            hash: TokenHash::of(""),
            key: fresh.key.clone(),
        },
    };
    Ok(issue(device, 0, fresh, now))
}

/// What a renewal does.
#[derive(Debug, Clone)]
pub(crate) enum Renewed {
    /// The token is the device's current one: its next tokens.
    Issued(Box<Issued>),
    /// The token is one the device's renewals replaced, so someone used
    /// it twice: the device goes.
    Reused(DeviceId),
    /// The device did not renew within its lifetime: it goes.
    Expired(DeviceId),
    /// Shoal issued no such token, or its device is gone.
    Refused,
}

/// The renewal of `device` with `presented`, the token it read as, from
/// `fresh` at `now`.
pub(crate) fn renewal(
    device: Option<&StoredDevice>,
    presented: &Renewal,
    fresh: &Fresh,
    now: UnixTime,
) -> Renewed {
    let Some(device) = device.filter(|device| device.id == presented.device) else {
        return Renewed::Refused;
    };
    if !presented.tagged_by(&device.renewal.key) {
        return Renewed::Refused;
    }
    if outlived(device, now) {
        return Renewed::Expired(device.id.clone());
    }
    let current = presented.generation == device.renewal.generation
        && TokenHash::of(presented.token().expose()) == device.renewal.hash;
    if !current {
        return Renewed::Reused(device.id.clone());
    }
    let next = device.renewal.generation + 1;
    let renewed = StoredDevice {
        last_used: now,
        ..device.clone()
    };
    Renewed::Issued(Box::new(issue(renewed, next, fresh, now)))
}

/// `device` with the tokens of renewal generation `generation` from
/// `fresh`, issued at `now`.
fn issue(mut device: StoredDevice, generation: u64, fresh: &Fresh, now: UnixTime) -> Issued {
    let renewal = Renewal::issue(&device.id, generation, &fresh.nonce, &device.renewal.key);
    let renewal = renewal.token();
    device.renewal.generation = generation;
    device.renewal.hash = TokenHash::of(renewal.expose());
    let expires_at = now + ACCESS_LIFETIME;
    let access = StoredAccess {
        hash: TokenHash::of(fresh.access.expose()),
        device: device.id.clone(),
        expires_at,
    };
    let tokens = DeviceTokens {
        device: device.id.clone(),
        access: fresh.access.clone(),
        access_expires_at: expires_at,
        renewal,
    };
    Issued {
        device,
        access,
        tokens,
    }
}

/// The device an access token stands for at `now`: none once it expired,
/// or for a token Shoal did not issue.
pub(crate) fn vouched(
    access: Option<&StoredAccess>,
    device: Option<&StoredDevice>,
    now: UnixTime,
) -> Option<VouchedDevice> {
    let access = access.filter(|access| now < access.expires_at)?;
    let device = device.filter(|device| device.id == access.device)?;
    Some(VouchedDevice {
        id: device.id.clone(),
        grant: device.grant,
    })
}

/// What a revocation removes: the client it names, and the devices that go
/// with it or that it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Revoking {
    pub(crate) client: Option<StoredClient>,
    pub(crate) devices: Vec<StoredDevice>,
}

/// What revoking `target` removes of `clients` and `devices`, refused for a
/// device or client none of them is.
pub(crate) fn revoking<'a>(
    clients: impl IntoIterator<Item = &'a StoredClient>,
    devices: impl IntoIterator<Item = &'a StoredDevice>,
    target: &Revocation,
) -> Result<Revoking> {
    let devices = devices.into_iter();
    let (client, devices) = match target {
        Revocation::Device(id) => {
            let named: Vec<StoredDevice> =
                devices.filter(|device| &device.id == id).cloned().collect();
            if named.is_empty() {
                let message = format!("no device is {id}; shoal network ls --devices lists them");
                return Err(Refusal::new(Reason::NotFound, message).into());
            }
            (None, named)
        }
        Revocation::Client(id) => {
            let Some(client) = clients.into_iter().find(|client| &client.id == id) else {
                let message = format!("no client is {id}; shoal network ls --devices lists them");
                return Err(Refusal::new(Reason::NotFound, message).into());
            };
            let of_client = devices.filter(|device| &device.client == id).cloned();
            (Some(client.clone()), of_client.collect())
        }
        Revocation::AllDevices => (None, devices.cloned().collect()),
    };
    Ok(Revoking { client, devices })
}

/// Whether `device` did not renew within [`DEVICE_LIFETIME`] by `now`.
fn outlived(device: &StoredDevice, now: UnixTime) -> bool {
    device.last_used + DEVICE_LIFETIME <= now
}

/// What `target` names among `clients`: a device by its ID, or a client
/// by its origin or app ID; none for any other text, such as a machine's
/// name.
pub(crate) fn named(clients: &[ClientDevices], target: &str) -> Option<Revocation> {
    let devices = clients.iter().flat_map(|client| &client.devices);
    if let Some(device) = devices
        .into_iter()
        .find(|device| device.id.as_str() == target)
    {
        return Some(Revocation::Device(device.id.clone()));
    }
    let id: ClientId = target.parse().ok()?;
    (clients.iter())
        .any(|client| client.client.id == id)
        .then_some(Revocation::Client(id))
}

/// What has expired at `now`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Expired {
    /// The devices that did not renew within [`DEVICE_LIFETIME`].
    pub(crate) devices: Vec<DeviceId>,
    /// The access tokens past their expiry, of the devices that stay.
    pub(crate) access_tokens: Vec<TokenHash>,
}

/// What of `devices` and `access_tokens` has expired at `now`.
pub(crate) fn expired<'a>(
    devices: impl IntoIterator<Item = &'a StoredDevice>,
    access_tokens: impl IntoIterator<Item = &'a StoredAccess>,
    now: UnixTime,
) -> Expired {
    let devices: Vec<DeviceId> = (devices.into_iter())
        .filter(|device| outlived(device, now))
        .map(|device| device.id.clone())
        .collect();
    let access_tokens = (access_tokens.into_iter())
        .filter(|access| access.expires_at <= now && !devices.contains(&access.device))
        .map(|access| access.hash.clone())
        .collect();
    Expired {
        devices,
        access_tokens,
    }
}

#[cfg(test)]
mod tests;
