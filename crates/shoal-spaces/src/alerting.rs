//! Shoal's alerts about the spaces, recorded in the transaction of the
//! change they report, as `docs/design/spaces.md#alerts-in-the-spaces-writes`
//! describes.
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::alerts::NewAlert;
use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_store::tree::{Receiver, TrackedAgents};
use shoal_store::{State, Write};

use crate::Spaces;
use crate::daemon::{Daemon, Records};
use crate::follow_ups::{FollowUp, FollowUps};

/// What records Shoal's alerts that go up the tree in a write of the
/// spaces' records. The agents that ran here as the write began, with the
/// conversions the write reads, decide where an alert goes, as the daemon
/// tracks agents.
#[derive(Clone)]
pub struct Alerting {
    records: Arc<dyn Records>,
    running: Vec<SpaceId>,
}

impl Alerting {
    pub fn agents(&self, state: &State) -> TrackedAgents {
        let mut agents = self.running.clone();
        agents.extend(crate::conversions::pending::converting_to_workspaces(state));
        TrackedAgents::of(&agents)
    }

    /// Record `alert` as `Notifications::record` does: for the coordinator
    /// of the space it names when its kind goes up the tree, or else for
    /// the user.
    pub fn notify(&self, tx: &Write<'_>, alert: NewAlert) -> Result<FollowUps> {
        let agents = self.agents(&tx.state());
        let coordination = self.records.coordination();
        let (_, alerted) = shoal_coordination::alerts::notify_in(tx, coordination, &agents, alert)?;
        Ok(FollowUps::alerted(alerted))
    }

    /// Send `alert` to `receiver`, a party of the tree, as what a space
    /// sends up goes once its receiver is known.
    pub fn alert_receiver(
        &self,
        tx: &Write<'_>,
        receiver: Receiver,
        alert: &NewAlert,
    ) -> Result<FollowUps> {
        let coordination = self.records.coordination();
        let (_, sent) =
            shoal_coordination::alerts::alert_receiver_in(tx, coordination, receiver, alert)?;
        Ok(FollowUps::call(FollowUp::Coordination(sent)))
    }

    /// [`tell_agent`] with these records.
    pub fn tell_agent(&self, tx: &Write<'_>, id: &SpaceId, alert: &NewAlert) -> Result<FollowUps> {
        tell_agent(tx, &*self.records, id, alert)
    }
}

/// Queue `alert` for the agent of the space `id`, which receives it once
/// it starts when it runs nowhere now. A space that refuses it is logged,
/// since the change the alert reports stands.
pub fn tell_agent(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
    alert: &NewAlert,
) -> Result<FollowUps> {
    let alerts = records.coordination().alerts();
    Ok(match alerts.queue_alert_in(tx, id, alert, false)? {
        Ok(queued) if queued.new => FollowUps::wake(Wake::Messages),
        Ok(_) => FollowUps::default(),
        Err(refused) => {
            crate::log!("{id}'s agent not told: {refused}");
            FollowUps::default()
        }
    })
}

impl Spaces {
    /// What records Shoal's alerts in the next write, which reads the
    /// agents that run here now.
    pub async fn alerting(&self, daemon: &dyn Daemon) -> Alerting {
        Alerting {
            records: self.records.clone(),
            running: daemon.executions().running_agent_workspaces().await,
        }
    }
}

#[cfg(test)]
mod tests;
