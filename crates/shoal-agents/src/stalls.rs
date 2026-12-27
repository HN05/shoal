//! Agents that stay idle with nothing left to start their next turn.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use crate::{
    Agents,
    daemon::Daemon,
    idle_wakes::sleep,
    lease_holders,
    messages::{self, WakingUnread},
    queue::asleep,
    state::AgentState,
    time::UnixTime,
    turn_state,
};

/// An idle agent that nothing is about to wake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stalled {
    /// The turn generation it is idle in.
    pub turn: i64,
    /// Whether Shoal stopped it between turns, rather than it running idle.
    pub asleep: bool,
}

impl Agents {
    /// The agent of the space `id` if it has been idle since `before` or
    /// earlier with nothing left to wait for: no unread alert wakes it, its
    /// own work asked for nothing that is yet to come, and it runs no
    /// subagent or background process. An agent put to sleep until an
    /// explicit undo is left alone.
    pub async fn stalled_agent(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        before: UnixTime,
    ) -> Result<Option<Stalled>> {
        let Some(stalled) = idle_since(&self.store.state(), id, before)? else {
            return Ok(None);
        };
        if self.own_work_waits(daemon, id).await? || self.runs_background_work(id).await? {
            return Ok(None);
        }
        Ok(Some(stalled))
    }

    async fn runs_background_work(&self, id: &SpaceId) -> Result<bool> {
        let (_, execution) = turn_state::turn_of(&self.store.state(), id);
        let Some(execution) = execution else {
            return Ok(false);
        };
        let turns = self.agent_turns().await?;
        Ok(turns.get(&execution).is_some_and(|turn| !turn.idle()))
    }
}

/// The agent of the space `id` if it is idle since `before` or earlier and
/// neither an unread alert nor an undo is to wake it.
fn idle_since(state: &State, id: &SpaceId, before: UnixTime) -> Result<Option<Stalled>> {
    if sleep::manual(state, id) || messages::waking_unread(state, id) != WakingUnread::Nothing {
        return Ok(None);
    }
    let asleep = asleep::between_turns(state, id);
    let since = match asleep {
        true => lease_holders::asleep_since(state, id)?,
        false => turn_state::current(state, id)
            .filter(|status| status.state == AgentState::Idle)
            .map(|status| status.since),
    };
    let turn = turn_state::turn_of(state, id).0.unwrap_or_default();
    Ok(since
        .filter(|since| *since <= before)
        .map(|_| Stalled { turn, asleep }))
}

#[cfg(test)]
mod tests;
