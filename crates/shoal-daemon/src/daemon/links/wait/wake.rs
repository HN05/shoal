use std::time::Duration;

use anyhow::Result;

use crate::{
    daemon::Manager,
    model::{AgentStatus, Space},
    time::UnixTime,
};
use shoal_agents::queue::wake::UpdateCheck;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_links::wait::poll::POLL_INTERVAL;
use shoal_protocol::space_names::SpaceSelector;

/// Longer than the hook waits between attempts of a wait that keeps failing.
pub(super) const UNWATCHED_WAKE_DELAY: Duration = Duration::from_secs(3 * 60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum WakePhase {
    Arming,
    Prompted,
}

impl WakePhase {
    fn waiting_for(due: bool) -> Self {
        match due {
            true => Self::Arming,
            false => Self::Prompted,
        }
    }
}

impl Manager {
    pub async fn wait_agent_wake(
        &self,
        selector: &SpaceSelector,
        due: bool,
        hooked: Option<&ExecutionId>,
    ) -> Result<()> {
        let space = self.spaces.space(selector).await?;
        let phase = WakePhase::waiting_for(due);
        // Subscribe before reading, so a change in between still wakes.
        let mut messages = self.signals.watch_messages();
        let mut queued = self.signals.watch_item_updates();
        let mut changed = self.signals.watch_agents();
        loop {
            self.agents.switch_before_wake(self, &space.id).await?;
            let (is_due, hold) = self.read_wake(&space, hooked, phase).await?;
            if is_due == due && !(due && self.agents.wrapper_outdated(&space.id).await) {
                return Ok(());
            }
            tokio::select! {
                Ok(()) = messages.changed() => {}
                Ok(()) = queued.changed() => {}
                Ok(()) = changed.changed() => {}
                () = self.agents.settle_clock().wait_out(hold) => {}
                () = tokio::time::sleep(POLL_INTERVAL) => {}
            }
        }
    }

    pub(crate) async fn wake_due(
        &self,
        space: &Space,
        hooked: Option<&ExecutionId>,
    ) -> Result<bool> {
        let (is_due, _) = self.read_wake(space, hooked, WakePhase::Arming).await?;
        Ok(is_due)
    }

    async fn read_wake(
        &self,
        space: &Space,
        hooked: Option<&ExecutionId>,
        phase: WakePhase,
    ) -> Result<(bool, Option<Duration>)> {
        let unread = self.agents.unread_messages(&space.id).await?;
        let hold = (self.agents)
            .message_hold(self, space, &unread.alerts)
            .await?;
        let messages_due = wake_messages_due(unread.wakes, hold, phase);
        let is_due = self
            .agent_wake_due(space, hooked, messages_due, phase)
            .await?;
        Ok((is_due, hold))
    }

    pub(crate) async fn updates_waiting(&self, selector: &SpaceSelector) -> Result<bool> {
        Ok(self.check_updates(selector).await? == UpdateCheck::Ready)
    }

    pub(crate) async fn check_updates(&self, selector: &SpaceSelector) -> Result<UpdateCheck> {
        let space = self.spaces.space(selector).await?;
        if self.agents.wakes_held(&space.id).await? {
            return Ok(UpdateCheck::Waiting);
        }
        if self.agents.unread_messages(&space.id).await?.wakes {
            return Ok(UpdateCheck::Ready);
        }
        Ok(match self.links.deliverable_updates(self, &space).await? {
            None => UpdateCheck::ItemsClaimed,
            Some(updates) if updates.is_empty() => UpdateCheck::Waiting,
            Some(_) => UpdateCheck::Ready,
        })
    }

    /// Reads without the item claims, so a caller may hold them.
    pub(crate) async fn agent_updates_recorded(&self, id: &SpaceId) -> Result<bool> {
        let space = self.spaces.space(&SpaceSelector::id(id)).await?;
        if self.agents.unread_messages(id).await?.wakes {
            return Ok(true);
        }
        self.links.updates_recorded(self, &space).await
    }

    /// Once prompted, the agent stays due while the updates are recorded, so a
    /// gate cleanup takes meanwhile cannot end that wait and prompt it again.
    pub(super) async fn wake_updates_due(&self, space: &Space, phase: WakePhase) -> Result<bool> {
        match phase {
            WakePhase::Arming => Ok(self
                .links
                .deliverable_updates(self, space)
                .await?
                .is_some_and(|updates| !updates.is_empty())),
            WakePhase::Prompted => self.links.updates_recorded(self, space).await,
        }
    }

    pub(super) async fn agent_wake_due(
        &self,
        space: &Space,
        hooked: Option<&ExecutionId>,
        messages_due: bool,
        phase: WakePhase,
    ) -> Result<bool> {
        if !self.wakeable(&space.id, hooked).await? || self.agents.wakes_held(&space.id).await? {
            return Ok(false);
        }
        Ok(messages_due || self.wake_updates_due(space, phase).await?)
    }

    async fn wakeable(&self, id: &SpaceId, hooked: Option<&ExecutionId>) -> Result<bool> {
        let state = crate::daemon::turn_state::get(&self.store.state(), id);
        let Some(idle) = state.filter(|status| status.state == crate::state::AgentState::Idle)
        else {
            return Ok(false);
        };
        Ok(match hooked {
            Some(execution) => self.hook_cannot_wake(id, execution, &idle).await,
            None => true,
        })
    }

    /// The hook runs as a turn ends, so it misses an agent at its first prompt
    /// and one whose last turn was interrupted.
    async fn hook_cannot_wake(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
        idle: &AgentStatus,
    ) -> bool {
        self.agents.waits_at_empty_prompt(id)
            || self.agents.turn_interrupted(execution).await
            || (idled_for(idle, UNWATCHED_WAKE_DELAY)
                && self.links.waits().unwatched_for(id, UNWATCHED_WAKE_DELAY))
    }
}

/// Once prompted, the agent stays due until it takes the messages or starts a
/// turn, so a message arriving meanwhile cannot end that wait and prompt it
/// again.
fn wake_messages_due(wakes: bool, hold: Option<Duration>, phase: WakePhase) -> bool {
    wakes && (hold.is_none() || phase == WakePhase::Prompted)
}

fn idled_for(idle: &AgentStatus, delay: Duration) -> bool {
    UnixTime::now().duration_since(idle.since) >= delay
}

#[cfg(test)]
mod tests;
