//! `shoal hub update`.
use std::time::Duration;

use anyhow::Result;
use shoal_core::update::{self, HOMEBREW_UPGRADE, Installed, RELEASES, Target};
use shoal_protocol::hub::{HubUpdate, link::Call, link::Reply};

use super::session::unexpected;
use crate::{
    Hub,
    daemon::Daemon,
    log,
    refusal::{Reason, Refusal},
};

/// How long a machine waits for the hub's update, which downloads and
/// unpacks a release.
const UPDATE_TIMEOUT: Duration = Duration::from_secs(30 * 60);

impl Hub {
    /// Install the latest release on the hub, on the hub itself or through
    /// this machine's link.
    pub async fn update_hub(&self, daemon: &dyn Daemon) -> Result<HubUpdate> {
        if self.is_hub(daemon) {
            return self.update_own_installation(Target::Latest).await;
        }
        let calls = self.hub_calls().await?;
        match calls
            .call_within(Call::Update { version: None }, UPDATE_TIMEOUT)
            .await?
        {
            Reply::Updated(updated) => Ok(updated),
            reply => Err(unexpected(reply)),
        }
    }

    /// Install the `target` release over the hub's own installation,
    /// refusing one that Homebrew installed or a development build.
    pub(super) async fn update_own_installation(&self, target: Target) -> Result<HubUpdate> {
        let installation = match Installed::current()? {
            Installed::Homebrew => {
                return Err(Refusal::new(
                    Reason::NotReady,
                    format!("Homebrew installed Shoal on the hub; run {HOMEBREW_UPGRADE} there"),
                )
                .into());
            }
            _ if cfg!(debug_assertions) => {
                return Err(Refusal::new(
                    Reason::NotReady,
                    "the hub runs a development build, which never replaces itself",
                )
                .into());
            }
            Installed::Downloaded(installation) => installation,
        };
        let installed = update::update(&self.http, RELEASES, &installation, &target).await?;
        if let Some(version) = &installed {
            log!("hub: installed Shoal {version}");
        }
        Ok(HubUpdate {
            previous: env!("CARGO_PKG_VERSION").to_owned(),
            installed,
            restarts: self.member.restarts(),
        })
    }
}
