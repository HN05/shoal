//! The devices subsystem as the daemon serves it: the interfaces it
//! implements for `shoal-devices` and the hub, and where a request of the
//! clients and devices goes, to this daemon's records or the hub's, as
//! `docs/design/devices.md` says.
use std::{collections::HashSet, sync::Arc, time::Duration};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_hub::session::Calls;
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::devices::{Keeping, Kept};
use shoal_store::Write;

use super::{Manager, log};
use crate::refusal::{Reason, Refusal};

/// How often the daemon removes the devices and access tokens that
/// expired.
const EXPIRY_SWEEP: Duration = Duration::from_secs(10 * 60);

/// Remove the devices and access tokens that expired, while this daemon
/// keeps them: as the hub, or in no network.
pub(super) async fn expire(manager: Arc<Manager>) {
    let mut interval = tokio::time::interval(EXPIRY_SWEEP);
    loop {
        interval.tick().await;
        let _operation = manager.gates.background_pass().await;
        let swept = async {
            if manager.shares_through_hub().await? {
                return Ok(());
            }
            manager.devices.expire(&*manager).await
        };
        if let Err(error) = manager.slow_record.pass("device expiry", swept).await {
            log!("device expiry: {error:#}");
        }
    }
}

/// What other subsystems keep of each device: its own app store entries.
pub(crate) struct DeviceEntries;

impl shoal_devices::daemon::DeviceRecords for DeviceEntries {
    fn forget_other_devices(&self, tx: &Write<'_>, kept: &HashSet<DeviceId>) -> Result<()> {
        shoal_apps::forget_other_devices(tx, kept);
        Ok(())
    }
}

impl shoal_devices::daemon::Machines for Manager {
    fn tell_revoked(&self, devices: Vec<DeviceId>) {
        self.hub.tell_devices_revoked(self, devices);
    }
}

impl shoal_hub::daemon::Devices for Manager {
    fn keep(&self, keeping: Keeping) -> BoxFuture<'_, Result<Kept>> {
        Box::pin(async move { passed_on(self.keep_here(keeping).await) })
    }

    fn hear_revoked(&self, devices: Vec<DeviceId>) {
        self.devices.hear_revoked(devices);
    }
}

impl Manager {
    /// `keeping` answered where the records are: by the hub once this
    /// machine joined one, with the link the answer came over, and else by
    /// this daemon.
    pub(crate) async fn keep_devices(
        &self,
        keeping: Keeping,
    ) -> Result<(Kept, Option<Arc<Calls>>)> {
        if !self.shares_through_hub().await? {
            return Ok((self.keep_here(keeping).await?, None));
        }
        let at_hub = self.hub.devices_at_hub(keeping).await;
        let (kept, calls) =
            at_hub.map_err(|error| Refusal::wrap(Reason::MachineUnreachable, error))?;
        Ok((taken(kept)?, Some(calls)))
    }

    /// `keeping` answered by this daemon's records.
    async fn keep_here(&self, keeping: Keeping) -> Result<Kept> {
        let devices = &self.devices;
        Ok(match keeping {
            Keeping::Client(id) => Kept::Client(devices.client(&id)),
            Keeping::Approve { client, account } => {
                Kept::Approved(devices.approve(client, account).await?)
            }
            Keeping::SignIn {
                client,
                account,
                name,
            } => Kept::Tokens(devices.sign_in(client, account, name).await?),
            Keeping::Renew(token) => Kept::Tokens(devices.renew(self, token).await?),
            Keeping::Vouch(access) => Kept::Vouched(devices.vouched(&access)?),
            Keeping::List => Kept::Listed(devices.list()),
            Keeping::Revoke(target) => Kept::Revoked(devices.revoke(self, target).await?),
        })
    }
}

/// `answered` as the hub passes it on: a refusal with its reason, which a
/// link's failure would lose.
fn passed_on(answered: Result<Kept>) -> Result<Kept> {
    answered.or_else(|error| match Reason::of(&error) {
        Some(reason) => Ok(Kept::Refused {
            reason,
            message: format!("{error:#}"),
        }),
        None => Err(error),
    })
}

/// What the hub kept, its refusal as an error.
fn taken(kept: Kept) -> Result<Kept> {
    match kept {
        Kept::Refused { reason, message } => Err(Refusal::new(reason, message).into()),
        kept => Ok(kept),
    }
}
