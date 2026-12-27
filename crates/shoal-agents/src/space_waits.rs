//! What a space waits on, whose arrival restores its asleep agent, as
//! [Idle sleep](../../../docs/design/agent-lifecycle.md#idle-sleep) names it.
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Read;
use shoal_store::tree::OwnAgents;

use crate::Agents;
use crate::daemon::{Daemon, Records};
use crate::handed_runs;

/// Which of the things a space waits on count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Counted {
    /// Each that restores an asleep agent.
    Restoring,
    /// Those its own work asked for, leaving out the activity of the items it
    /// follows and its reviews' findings.
    OwnWork,
}

impl Agents {
    /// Whether the space `id` waits on something that restores its asleep
    /// agent: a `shoal sleep` timer, a turn retry, a `shoal run` command
    /// that outlived the agent's stop, an open PR or unfinished CI run it
    /// watches, a thread it opened that waits for its holder, a request that
    /// waits for a decision, or a space below it on any machine whose agent
    /// can still report on its own. Below it on another machine, a space
    /// whose items' activity reaches its agent counts too.
    pub async fn space_waits(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        self.waits(daemon, id, Counted::Restoring).await
    }

    /// [`Self::space_waits`] for what the space's own work asked for: what
    /// its agent may have ended its turn to wait for. Counts every unfinished
    /// `shoal run` command.
    pub(crate) async fn own_work_waits(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        self.waits(daemon, id, Counted::OwnWork).await
    }

    async fn waits(&self, daemon: &dyn Daemon, id: &SpaceId, counted: Counted) -> Result<bool> {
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
                recorded_waits((db, &*records), &id, &own, below, counted)
            })
            .await
    }
}

/// What reads the spaces below a space here: those of this machine below
/// it through spaces on other machines, and the spaces whose agent can
/// still report on its own.
struct Below<'a> {
    reached: &'a [SpaceId],
    working: &'a HashSet<SpaceId>,
}

/// Whether what the store records keeps the space `id` waiting, the spaces
/// `own` having agents of their own, by what is `counted`.
fn recorded_waits(
    (db, records): (&Read<'_>, &dyn Records),
    id: &SpaceId,
    own: &OwnAgents,
    below: Below<'_>,
    counted: Counted,
) -> Result<bool> {
    if works_below(db, id, below)? || records.approvals().waits_for_decision(db, id)? {
        return Ok(true);
    }
    Ok(match counted {
        Counted::Restoring => {
            handed_runs::awaited_by_stopped_agent(db.state(), id)
                || records.links().awaits_item_activity(db, id, own)?
                || records.threads().waits_for_holder(db, id)?
        }
        Counted::OwnWork => {
            handed_runs::unfinished(db.state(), id) || records.threads().awaits_answer(db, id)?
        }
    })
}

/// Whether a space of this machine below the space `id`, directly or
/// through spaces on other machines, has one of the `below` working agents.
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
