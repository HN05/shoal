//! `shoal update` on a machine of a hub.
use std::time::Duration;

use anyhow::Result;
use shoal_core::update::{self, HOMEBREW_UPGRADE, Installed, RELEASES, Target};
use shoal_protocol::hub::{HubUpdate, Updating, link::Call, link::Reply};

use super::session::unexpected;
use crate::{
    Hub,
    daemon::Daemon,
    log,
    member::reads_state,
    membership,
    refusal::{Reason, Refusal},
};

/// How long a machine waits for the hub's update, which downloads and
/// unpacks a release.
const UPDATE_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// The release a hub runs, as its refusal of this machine's signed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HubRelease {
    pub version: String,
    /// The version of the state that release writes.
    pub schema: i64,
}

/// What this machine is to the hub, as `shoal update` decides by it.
#[derive(Debug)]
enum Role {
    /// The hub, or a machine in no hub.
    OnItsOwn,
    /// A machine joined to a hub that refuses it for running another
    /// release than the hub's.
    Refused(HubRelease),
    Joined,
}

/// Where `shoal update` installs a release.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// This machine installs `version`, or the latest.
    Here(Option<String>),
    /// The hub installs `version`, or the latest.
    Hub(Option<String>),
}

/// Where `shoal update` installs the release `asked` names, or the latest,
/// on a machine in `role`, whose state is at version `state`.
fn place(role: Role, asked: Option<String>, state: i64) -> Result<Place, Refusal> {
    match role {
        Role::OnItsOwn => Ok(Place::Here(asked)),
        Role::Joined => Ok(Place::Hub(asked)),
        Role::Refused(hub) if !reads_state(hub.schema, state) => Err(Refusal::new(
            Reason::NotReady,
            format!(
                "the hub runs Shoal {}, which cannot read the state this machine keeps; run shoal update on the hub",
                hub.version
            ),
        )),
        Role::Refused(hub) => match asked {
            Some(asked) if asked != hub.version => Err(Refusal::new(
                Reason::NotReady,
                format!(
                    "the hub runs Shoal {} and refuses this machine's release, so this machine installs only {0}; run shoal update without --version, or shoal update --version {asked} on the hub",
                    hub.version
                ),
            )),
            _ => Ok(Place::Here(Some(hub.version))),
        },
    }
}

impl Hub {
    /// Have the hub this machine joined install the latest release, or
    /// exactly `version`. The hub and a machine in no hub install it
    /// themselves, and a machine the hub refuses for its release installs
    /// the hub's.
    pub async fn update_through_hub(
        &self,
        daemon: &dyn Daemon,
        version: Option<String>,
    ) -> Result<Updating> {
        let state = self.store.state_version();
        match place(self.update_role(daemon), version, state)? {
            Place::Here(version) => Ok(Updating::Here { version }),
            Place::Hub(version) => self.update_hub(version).await.map(Updating::Hub),
        }
    }

    fn update_role(&self, daemon: &dyn Daemon) -> Role {
        if self.is_hub(daemon) || membership::load(&self.store.state()).is_none() {
            return Role::OnItsOwn;
        }
        match self.member.refused_for_release() {
            Some(release) => Role::Refused(release),
            None => Role::Joined,
        }
    }

    /// Have the hub install `version`, or the latest, through this
    /// machine's link.
    async fn update_hub(&self, version: Option<String>) -> Result<HubUpdate> {
        let calls = self.hub_calls().await?;
        match calls
            .call_within(Call::Update { version }, UPDATE_TIMEOUT)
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

#[cfg(test)]
mod tests;
