//! The clients and devices that reach Shoal through a gateway: their
//! records, their tokens and the checks of them, as
//! `docs/design/devices.md` describes them.
use std::sync::Arc;

use anyhow::Result;
use shoal_core::refusal::{Reason, Refusal};
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::{
    devices::{
        AccessToken, Client, ClientDevices, ClientId, DeviceName, DeviceTokens, GatewayCredential,
        RenewalToken, Revocation, RevokedDevices, VouchedDevice,
    },
    time::UnixTime,
};
use shoal_store::{Store, Write};
use tokio::sync::broadcast;

pub mod daemon;
mod decide;
mod migrations;
mod records;
mod tokens;

pub use migrations::SCHEMA;

use decide::{Approval, Issued, Renewed, SignIn};
use tokens::{Fresh, TokenHash};

/// Revocations a connection may fall behind on before it closes as if its
/// device were among them.
const REVOCATIONS_KEPT: usize = 64;

pub struct Devices {
    store: Store,
    records: Arc<dyn daemon::DeviceRecords>,
    /// The devices each revocation or expiry removed, which ends their
    /// connections.
    revoked: broadcast::Sender<Arc<[DeviceId]>>,
}

/// A connection's view of the revocations from when it opened.
pub struct Revocations(broadcast::Receiver<Arc<[DeviceId]>>);

impl Revocations {
    /// Wait until `device` is revoked, or until the connection fell so far
    /// behind that it cannot tell, which ends it the same way.
    pub async fn of(&mut self, device: &DeviceId) {
        loop {
            match self.0.recv().await {
                Ok(revoked) if revoked.contains(device) => return,
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }
}

impl Devices {
    pub fn new(store: Store, records: Arc<dyn daemon::DeviceRecords>) -> Self {
        Self {
            store,
            records,
            revoked: broadcast::Sender::new(REVOCATIONS_KEPT),
        }
    }

    /// The revocations from now on. A connection takes this before it
    /// checks its token, so no revocation slips between the two.
    pub fn revocations(&self) -> Revocations {
        Revocations(self.revoked.subscribe())
    }

    /// End the connections of `devices`, which this daemon, or the hub
    /// that keeps the records, removed.
    pub fn hear_revoked(&self, devices: Vec<DeviceId>) {
        if !devices.is_empty() {
            // Nobody listens while no device is connected.
            let _ = self.revoked.send(devices.into());
        }
    }

    /// Run what a removal of devices left to do after its commit: end
    /// their connections here and on the other machines.
    fn follow_up(&self, daemon: &dyn daemon::Machines, follow_ups: FollowUps) {
        let FollowUps { removed } = follow_ups;
        if !removed.is_empty() {
            daemon.tell_revoked(removed.clone());
            self.hear_revoked(removed);
        }
    }

    /// The client `id`, none until the user approves it.
    pub fn client(&self, id: &ClientId) -> Option<Client> {
        let state = self.store.state();
        records::client(&state, id).map(records::StoredClient::client)
    }

    /// Record the client `id`, which `account` approves at a sign-in.
    pub async fn approve(&self, id: ClientId, account: String) -> Result<Client> {
        self.store
            .write(move |tx| {
                let state = tx.state();
                let recorded = records::client(&state, &id);
                Ok(
                    match decide::approval(recorded, id, account, UnixTime::now()) {
                        Approval::Recorded(client) => client.client(),
                        Approval::New(client) => {
                            let approved = client.client();
                            records::put_client(tx, client);
                            approved
                        }
                    },
                )
            })
            .await
    }

    /// Sign in a new device of the client `client`, as `account`, under the
    /// name its app gives it, and give it its first tokens.
    pub async fn sign_in(
        &self,
        client: ClientId,
        account: String,
        name: DeviceName,
    ) -> Result<DeviceTokens> {
        let fresh = Fresh::draw()?;
        let request = SignIn {
            client,
            account,
            name,
        };
        self.store
            .write(move |tx| {
                let state = tx.state();
                let client = records::client(&state, &request.client);
                let issued = decide::sign_in(client, request, &fresh, UnixTime::now())?;
                Ok(record_issued(tx, issued))
            })
            .await
    }

    /// The next tokens of the device whose renewal token is `token`. A
    /// token its renewals replaced revokes the device.
    pub async fn renew(
        &self,
        daemon: &dyn daemon::Machines,
        token: RenewalToken,
    ) -> Result<DeviceTokens> {
        let Some(presented) = tokens::Renewal::read(&token) else {
            return Err(signed_out("Shoal issued no such renewal token"));
        };
        let fresh = Fresh::draw()?;
        let records = self.records.clone();
        let renewed = self
            .store
            .write(move |tx| {
                let state = tx.state();
                let device = records::device(&state, &presented.device);
                let renewed = decide::renewal(device, &presented, &fresh, UnixTime::now());
                Ok(match renewed {
                    Renewed::Issued(issued) => Renewal::Issued(record_issued(tx, *issued)),
                    Renewed::Reused(id) => {
                        Renewal::Reused(remove_devices(tx, &*records, vec![id])?)
                    }
                    Renewed::Expired(id) => {
                        Renewal::Expired(remove_devices(tx, &*records, vec![id])?)
                    }
                    Renewed::Refused => Renewal::Refused,
                })
            })
            .await?;
        match renewed {
            Renewal::Issued(tokens) => Ok(tokens),
            Renewal::Refused => Err(signed_out(
                "Shoal issued no such renewal token, or its device is gone",
            )),
            Renewal::Reused(follow_ups) => {
                self.follow_up(daemon, follow_ups);
                Err(signed_out(
                    "the renewal token was used before, so its device is revoked",
                ))
            }
            Renewal::Expired(follow_ups) => {
                self.follow_up(daemon, follow_ups);
                Err(signed_out(
                    "the device did not renew in time, so it is removed",
                ))
            }
        }
    }

    /// The device `access` stands for now, refused once the token expired
    /// or its device is gone.
    pub fn vouched(&self, access: &AccessToken) -> Result<VouchedDevice> {
        let state = self.store.state();
        let stored = records::access(&state, &TokenHash::of(access.expose()));
        let device = stored.and_then(|stored| records::device(&state, &stored.device));
        decide::vouched(stored, device, UnixTime::now())
            .ok_or_else(|| signed_out("the access token expired, or its device is gone"))
    }

    /// Every client, with its devices.
    pub fn list(&self) -> Vec<ClientDevices> {
        let state = self.store.state();
        let devices: Vec<_> = records::devices(&state).collect();
        (records::clients(&state))
            .map(|client| ClientDevices {
                client: client.client(),
                devices: (devices.iter())
                    .filter(|device| device.client == client.id)
                    .map(|device| device.device())
                    .collect(),
            })
            .collect()
    }

    /// Revoke what `target` names, ending its devices' connections.
    pub async fn revoke(
        &self,
        daemon: &dyn daemon::Machines,
        target: Revocation,
    ) -> Result<RevokedDevices> {
        let records = self.records.clone();
        let (revoked, follow_ups) = self
            .store
            .write(move |tx| {
                let state = tx.state();
                let plan =
                    decide::revoking(records::clients(&state), records::devices(&state), &target)?;
                let ids = (plan.devices.iter()).map(|device| device.id.clone());
                let follow_ups = remove_devices(tx, &*records, ids.collect())?;
                if let Some(client) = &plan.client {
                    records::remove_client(tx, &client.id);
                }
                let revoked = RevokedDevices {
                    client: plan.client.as_ref().map(records::StoredClient::client),
                    devices: (plan.devices.iter())
                        .map(records::StoredDevice::device)
                        .collect(),
                };
                Ok((revoked, follow_ups))
            })
            .await?;
        self.follow_up(daemon, follow_ups);
        Ok(revoked)
    }

    /// Remove the devices that did not renew within their lifetime, and the
    /// access tokens that expired. Other subsystems forget what they keep
    /// of any device the records lack, such as one a pairing code joined.
    pub async fn expire(&self, daemon: &dyn daemon::Machines) -> Result<()> {
        let records = self.records.clone();
        let follow_ups = self
            .store
            .write(move |tx| {
                let state = tx.state();
                let expired = decide::expired(
                    records::devices(&state),
                    records::access_tokens(&state),
                    UnixTime::now(),
                );
                for access in &expired.access_tokens {
                    records::remove_access(tx, access);
                }
                remove_devices(tx, &*records, expired.devices)
            })
            .await?;
        self.follow_up(daemon, follow_ups);
        Ok(())
    }
}

/// What a renewal did.
enum Renewal {
    Issued(DeviceTokens),
    /// It revoked the device, whose token was used twice.
    Reused(FollowUps),
    /// It removed the device, which did not renew in time.
    Expired(FollowUps),
    Refused,
}

/// What a removal of devices leaves to run after its commit, through
/// [`Devices::follow_up`].
#[must_use]
struct FollowUps {
    /// The devices removed, whose connections end.
    removed: Vec<DeviceId>,
}

/// What `target`, as `shoal network revoke` takes it, names among
/// `clients`: a device by its ID, or a client by its origin or app ID; none
/// for any other text, which names a machine.
pub fn named(clients: &[ClientDevices], target: &str) -> Option<Revocation> {
    decide::named(clients, target)
}

/// A new credential for the gateway the daemon starts, which it presents
/// with each request.
pub fn gateway_credential() -> Result<GatewayCredential> {
    Ok(GatewayCredential::from(tokens::random()?))
}

/// Record what a sign-in or renewal issued, returning its tokens.
fn record_issued(tx: &Write<'_>, issued: Issued) -> DeviceTokens {
    records::put_device(tx, issued.device);
    records::put_access(tx, issued.access);
    issued.tokens
}

/// Remove the devices `removed`, with their access tokens, and have
/// `records` forget what other subsystems keep of every device the records
/// no longer hold.
fn remove_devices(
    tx: &Write<'_>,
    records: &dyn daemon::DeviceRecords,
    removed: Vec<DeviceId>,
) -> Result<FollowUps> {
    for id in &removed {
        records::remove_device(tx, id);
    }
    let state = tx.state();
    let kept = records::devices(&state).map(|device| device.id.clone());
    records.forget_other_devices(tx, &kept.collect())?;
    Ok(FollowUps { removed })
}

/// The refusal of a device's token, after which its app signs in again.
fn signed_out(why: &str) -> anyhow::Error {
    Refusal::new(Reason::SignedOut, format!("{why}; sign in again")).into()
}

#[cfg(test)]
mod stand_in;
#[cfg(test)]
mod tests;
