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

/// The hub looks the release up before it records the rollout.
const UPDATE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HubRelease {
    pub version: String,
    pub schema: i64,
}

#[derive(Debug)]
enum Role {
    Hub,
    OnItsOwn,
    Refused(HubRelease),
    Joined,
}

#[derive(Debug, PartialEq, Eq)]
enum Place {
    Here {
        version: Option<String>,
        hub_release: Option<String>,
    },
    RollOut(Option<String>),
    Hub(Option<String>),
}

/// A machine the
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
