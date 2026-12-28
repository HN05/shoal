//! News of this machine for the agents whose alerts coordination queues.
use anyhow::Result;
use shoal_daemon_base::alerts::NewAlert;
use shoal_daemon_base::notifications::{Alerted, owner_and, tell_machine_in as tell_in};
use shoal_store::Write;
use shoal_store::tree::TrackedAgents;

use super::Sent;
use crate::daemon::Records;

/// Record `alert` for this machine's owner and each of `agents`, those
/// running here, as [`shoal_daemon_base::notifications::tell_machine_in`]
/// does.
pub fn tell_machine_in(
    tx: &Write<'_>,
    records: &dyn Records,
    agents: &TrackedAgents,
    alert: &NewAlert,
) -> Result<(Sent, Alerted)> {
    // The machine's news asks nothing of an agent, so none starts a turn.
    let passing = alert.clone().waking(false);
    tell_in(tx, alert, &owner_and(agents.spaces()), |space| {
        (records.alerts()).queue_alert_in(tx, space, &passing, false)
    })
}

#[cfg(test)]
mod tests;
