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
    /// This machine installs `version`, or the latest, while its hub, if
    /// it refuses this machine, runs `hub_release`.
    Here {
        version: Option<String>,
        hub_release: Option<String>,
    },
    /// The hub installs `version`, or the latest.
    Hub(Option<String>),
}

/// Where `shoal update` installs the release `asked` names, or the latest,
/// on a machine in `role`, whose state is at version `state`. A machine the
/// hub refuses cannot reach the hub, so it installs the release here: the
/// hub's, unless `asked` names another.
fn place(role: Role, asked: Option<String>, state: i64) -> Result<Place, Refusal> {
    match role {
        Role::OnItsOwn => Ok(Place::Here {
            version: asked,
            hub_release: None,
        }),
        Role::Joined => Ok(Place::Hub(asked)),
        Role::Refused(hub) => {
            let version = asked.unwrap_or_else(|| hub.version.clone());
            if version == hub.version && !reads_state(hub.schema, state) {
                return Err(Refusal::new(
                    Reason::NotReady,
                    format!(
                        "the hub runs Shoal {version}, which cannot read the state this machine keeps; run shoal update on the hub"
                    ),
                ));
            }
            Ok(Place::Here {
                version: Some(version),
                hub_release: Some(hub.version),
            })
        }
    }
}

impl Hub {
    /// Have the hub this machine joined install the latest release, or
    /// exactly `version`. The hub, a machine in no hub and a machine the
    /// hub refuses install it themselves; the last installs the hub's
    /// release unless `version` names another.
    pub async fn update_through_hub(
        &self,
        daemon: &dyn Daemon,
        version: Option<String>,
    ) -> Result<Updating> {
        let state = self.store.state_version();
        match place(self.update_role(daemon), version, state)? {
            Place::Here {
                version,
                hub_release,
            } => Ok(Updating::Here {
                version,
                hub_release,
            }),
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
