//! Shoal's alerts about the agents, recorded in the transaction of the
//! change they report, as `docs/design/agents.md#alerts-in-the-agents-writes`
//! describes.
use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::alerts::{About, AlertKind, NewAlert};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_store::{Write, tree::TrackedAgents};

use crate::Agents;
use crate::daemon::{AlertRecords, Records};
use crate::follow_ups::FollowUps;
use crate::restarts::failures::Failures;

/// What records Shoal's alerts in a write of the agents' records. The
/// agents that ran here as the write began, with the conversions the write
/// reads, decide where an alert goes up, as the daemon tracks agents.
#[derive(Clone)]
pub struct Alerting {
    alerts: Arc<dyn AlertRecords>,
    records: Arc<dyn Records>,
    running: Vec<SpaceId>,
    restart_failures: Failures,
}

impl Alerting {
    /// What records the alert of a restart that the write fails.
    pub(crate) fn restart_failures(&self) -> &Failures {
        &self.restart_failures
    }

    /// Leave the agents of the spaces `gone` out, as those that went to
    /// other machines.
    pub(crate) fn without(mut self, gone: &HashSet<SpaceId>) -> Self {
        self.running.retain(|space| !gone.contains(space));
        self
    }

    pub fn notify(&self, tx: &Write<'_>, alert: NewAlert) -> Result<FollowUps> {
        let mut agents = self.running.clone();
        agents.extend(self.records.spaces().converting_to_workspaces(&tx.state()));
        let alerted = (self.alerts).notify(tx, &TrackedAgents::of(&agents), alert)?;
        Ok(FollowUps::alerted(alerted))
    }

    /// [`Self::notify`] of an event in the space `id`, named `name`.
    pub fn notify_space(
        &self,
        tx: &Write<'_>,
        (name, id): (&SpaceName, &SpaceId),
        kind: AlertKind,
        message: String,
    ) -> Result<FollowUps> {
        self.notify(tx, NewAlert::shoal(kind, About::space(name, id), message))
    }

    /// [`Self::notify`] of an event in a space known by `name` alone, or in
    /// none.
    pub fn notify_named(
        &self,
        tx: &Write<'_>,
        name: Option<&SpaceName>,
        kind: AlertKind,
        message: String,
    ) -> Result<FollowUps> {
        self.notify(tx, NewAlert::shoal(kind, About::named(name), message))
    }
}

#[cfg(test)]
impl Alerting {
    /// What records each alert for the user, with no agent running here.
    pub(crate) fn for_user() -> Self {
        let recorded = crate::stand_in::Recorded::default();
        let records = crate::stand_in::SuppliedRecords::recorded(&recorded);
        let alerts: Arc<dyn AlertRecords> = Arc::new(recorded);
        Self {
            restart_failures: Failures::new(alerts.clone()),
            alerts,
            records: Arc::new(records),
            running: Vec::new(),
        }
    }
}

impl Agents {
    /// What records Shoal's alerts in the next write, which reads the
    /// agents that run here now.
    pub(crate) async fn alerting(&self) -> Alerting {
        Alerting {
            alerts: self.alerts.clone(),
            records: self.records.clone(),
            running: self.running_agent_workspaces().await,
            restart_failures: self.restarts.failures.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
