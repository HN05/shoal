//! Shoal's alerts, which the agents record in their own transactions.
use anyhow::Result;
use shoal_agents::daemon::AlertRecords;
use shoal_daemon_base::{alerts::NewAlert, notifications::Alerted};
use shoal_store::{Write, tree::TrackedAgents};

use crate::daemon::coordination_service::CoordinationRecords;

/// Routes the agents' alerts as coordination routes its own, with its
/// records.
pub(crate) struct AgentAlerts(pub(crate) CoordinationRecords);

impl AlertRecords for AgentAlerts {
    fn notify(&self, tx: &Write<'_>, agents: &TrackedAgents, alert: NewAlert) -> Result<Alerted> {
        let (_, alerted) = shoal_coordination::alerts::notify_in(tx, &self.0, agents, alert)?;
        Ok(alerted)
    }
}
