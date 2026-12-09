//! `shoal update` on a machine of a hub.
use std::time::Duration;

use anyhow::Result;
use shoal_core::update::Target;
use shoal_protocol::hub::{HubUpdate, Updating, link::Call, link::Reply};

use super::session::unexpected;
use crate::{
    Hub,
    daemon::Daemon,
    member::reads_state,
    membership,
    refusal::{Reason, Refusal},
};

/// How long a machine waits for the hub to record its rollout, which
/// looks the release up first.
const UPDATE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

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
    /// The hub itself, which rolls the release out.
    Hub,
    /// A machine in no hub.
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
    /// This machine, the hub, rolls `version`, or the latest, out.
    RollOut(Option<String>),
    /// The hub this machine joined rolls `version`, or the latest, out.
    Hub(Option<String>),
}

/// Where `shoal update` installs the release `asked` names, or the latest,
/// on a machine in `role`, whose state is at version `state`. A machine the
/// hub refuses cannot reach the hub, so it installs the release here: the
/// hub's, unless `asked` names another.
fn place(role: Role, asked: Option<String>, state: i64) -> Result<Place, Refusal> {
    match role {
        Role::Hub => Ok(Place::RollOut(asked)),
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
    /// Have the hub roll the latest release out, or exactly `version`. A
    /// machine in no hub and a machine the hub refuses install it
    /// themselves; the last installs the hub's release unless `version`
    /// names another.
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
            Place::RollOut(version) => {
                (self.roll_out(Target::of(version)).await).map(Updating::Hub)
            }
            Place::Hub(version) => self.update_hub(version).await.map(Updating::Hub),
        }
    }

    fn update_role(&self, daemon: &dyn Daemon) -> Role {
        if self.is_hub(daemon) {
            return Role::Hub;
        }
        if membership::load(&self.store.state()).is_none() {
            return Role::OnItsOwn;
        }
        match self.member.refused_for_release() {
            Some(release) => Role::Refused(release),
            None => Role::Joined,
        }
    }

    /// Have the hub roll `version`, or the latest, out through this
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
}

#[cfg(test)]
mod tests;
