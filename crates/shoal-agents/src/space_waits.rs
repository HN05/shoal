use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Read;
use shoal_store::tree::OwnAgents;

use crate::Agents;
use crate::daemon::{Daemon, Records};
use crate::handed_runs;

impl Agents {
    /// Of a space on another machine below it, activity on its items that
    /// reaches the agent counts too.
    pub async fn space_waits(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        if self.wake_timer_set(id) || self.waiting_turn_retry(id).await?.is_some() {
            return Ok(true);
        }
        let elsewhere = daemon.elsewhere();
        if elsewhere.awaits_below_elsewhere(id).await {
            return Ok(true);
        }
        let reached = elsewhere.reached_through_elsewhere(id).await;
        let own = self.own_agents().await?;
        let working = self.working_agent_spaces().await?;
        let (id, records) = (id.to_owned(), self.records.clone());
        (self.store)
            .read(move |db| {
                let below = Below {
                    reached: &reached,
                    working: &working,
                };
                recorded_waits(db, &*records, &id, &own, below)
            })
            .await
    }
}

struct Below<'a> {
    reached: &'a [SpaceId],
    working: &'a HashSet<SpaceId>,
}

fn recorded_waits(
    db: &Read<'_>,
    records: &dyn Records,
    id: &SpaceId,
    own: &OwnAgents,
    below: Below<'_>,
) -> Result<bool> {
    Ok(works_below(db, id, below)?
        || handed_runs::awaited_by_stopped_agent(db.state(), id)
        || records.links().awaits_item_activity(db, id, own)?
        || records.threads().waits_for_holder(db, id)?
        || records.approvals().waits_for_decision(db, id)?)
}

fn works_below(db: &Read<'_>, id: &SpaceId, below: Below<'_>) -> Result<bool> {
    for root in std::iter::once(id).chain(below.reached) {
        let subtree = shoal_store::tree::subtree(db.state(), root);
        if (subtree.iter()).any(|space| space != id && below.working.contains(space)) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
