//! What a space waits on, whose arrival restores its asleep agent, as
//! [Idle sleep](../../../docs/design/agent-lifecycle.md#idle-sleep) names it.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_store::tree::OwnAgents;

use crate::Agents;
use crate::daemon::{Daemon, Records};

impl Agents {
    /// Whether the space `id` waits on something that restores its asleep
    /// agent: a `shoal sleep` timer, a turn retry, an open PR or unfinished
    /// CI run it watches, a thread it opened that waits for its holder, a
    /// request that waits for a decision, or a space below it, here or on
    /// another machine, whose agent can still report on its own.
    pub async fn space_waits(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        if self.wake_timer_set(id).await? || self.waiting_turn_retry(id).await?.is_some() {
            return Ok(true);
        }
        if daemon.elsewhere().works_below_elsewhere(id).await {
            return Ok(true);
        }
        let own = self.own_agents().await?;
        let working = self.working_agent_spaces().await?;
        let (id, records) = (id.to_owned(), self.records.clone());
        (self.store)
            .read(move |db| recorded_waits(db, &*records, &id, &own, &working))
            .await
    }

    /// The spaces whose agent can still report on its own besides those
    /// that run: one whose execution is recorded, or that waits in the agent
    /// queue. An agent saved for `shoal resume` and a failed launch report
    /// nothing until someone acts.
    async fn working_agent_spaces(&self) -> Result<HashSet<SpaceId>> {
        let mut working = self.recorded_agent_spaces().await?;
        working.extend(self.admissible_agent_workspaces().await?);
        Ok(working)
    }
}

/// Whether what the store records keeps the space `id` waiting, the spaces
/// `own` having agents of their own, of which those that run and those
/// `working` can still report on their own.
fn recorded_waits(
    db: &Connection,
    records: &dyn Records,
    id: &SpaceId,
    own: &OwnAgents,
    working: &HashSet<SpaceId>,
) -> Result<bool> {
    let below = shoal_store::tree::subtree(db, id)?;
    Ok(below
        .iter()
        .any(|space| space != id && (own.runs(space) || working.contains(space)))
        || records.links().awaits_item_activity(db, id, own)?
        || records.threads().waits_for_holder(db, id)?
        || records.approvals().waits_for_decision(db, id)?)
}

#[cfg(test)]
mod tests;
