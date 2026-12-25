//! A turn that updates started would fail as the last one did, so they stay
//! unread until the retry's message, or an alert from the user or another
//! agent, wakes the agent.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use super::RESET_MARGIN;
use crate::{Agents, daemon::Daemon, messages, state::TurnFailure, time::UnixTime};

impl Agents {
    /// Alerts from another agent wake it, and one from the user unless no other
    /// profile could take the agent when it came.
    pub async fn wakes_held(&self, id: &SpaceId) -> Result<bool> {
        let (state, now) = (self.store.state(), UnixTime::now());
        let switching = self.records.spaces().switching_agent(&state, id);
        if switching || crate::idle_wakes::sleep::manual(&state, id) {
            return Ok(true);
        }
        let party_waits = match self.user_holds.holds(id) {
            true => messages::agent_alert_unread(&state, id),
            false => messages::party_alert_unread(&state, id),
        };
        Ok(!party_waits && waits_for_lift(&state, id, now))
    }

    pub async fn switch_before_wake(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        let (state, now) = (self.store.state(), UnixTime::now());
        if self.wakes_held(id).await? || !waits_for_lift(&state, id, now) {
            return Ok(());
        }
        let from_user = !self.user_holds.holds(id) && messages::user_alert_unread(&state, id);
        self.switch_on_wake(daemon, id, from_user).await;
        Ok(())
    }
}

fn waits_for_lift(state: &State, id: &SpaceId, now: UnixTime) -> bool {
    super::store::get(state, id).is_some_and(|recorded| waits_for_limit(&recorded, now))
}

/// After that, an update may start a turn as the retry would.
fn waits_for_limit(recorded: &super::store::Recorded, now: UnixTime) -> bool {
    let retry = &recorded.retry;
    let waits = match retry.limit {
        Some(_) => retry.due_at > now,
        None => {
            retry.failure == TurnFailure::RateLimited
                && (retry.resets_at).is_some_and(|reset| reset > now - RESET_MARGIN)
        }
    };
    !recorded.delivered && waits
}

#[cfg(test)]
mod tests;
