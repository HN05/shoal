//! The connections of devices across the network: the hub tells each
//! connected machine which devices went, and a machine closes the
//! connections it checked through a link once that link ends, as
//! `docs/design/devices.md` says.
use std::sync::Arc;

use anyhow::Result;
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::{
    devices::{Keeping, Kept},
    hub::link::{Call, Reply},
};

use crate::{
    Hub,
    daemon::Daemon,
    log,
    session::{Calls, unexpected},
};

impl Hub {
    /// As the hub: tell each connected machine that `devices` went. A
    /// machine the hub cannot tell loses its link, which closes every
    /// connection it checked through that link.
    pub fn tell_devices_revoked(self: &Arc<Self>, daemon: &dyn Daemon, devices: Vec<DeviceId>) {
        if !self.is_hub(daemon) {
            return;
        }
        for id in self.links.connected() {
            let Some(calls) = self.links.calls(&id) else {
                continue;
            };
            let call = Call::DevicesRevoked {
                devices: devices.clone(),
            };
            let hub = self.clone();
            tokio::spawn(async move {
                if let Err(error) = calls.call(call).await {
                    log!(
                        "hub: could not tell machine {id} which devices went, so its link ends: {error:#}"
                    );
                    hub.links.stop(&id);
                }
            });
        }
    }

    /// As a machine: the hub's answer to `keeping`, with the calls of the
    /// link it came over.
    pub async fn devices_at_hub(&self, keeping: Keeping) -> Result<(Kept, Arc<Calls>)> {
        let calls = self.hub_calls().await?;
        match calls.call(Call::Devices { keeping }).await? {
            Reply::Devices(kept) => Ok((kept, calls)),
            reply => Err(unexpected(reply)),
        }
    }

    /// Wait until this machine's link to the hub, whose calls are `calls`,
    /// is no longer open.
    pub async fn hub_link_ends(&self, calls: &Arc<Calls>) {
        self.member.link_ends(calls).await;
    }
}

#[cfg(test)]
mod tests;
