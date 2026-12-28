//! Whether an idle agent is due a wake for its messages or the updates
//! queued for it, for a launcher whose agent has no hook to wake it.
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

/// How long no wait may run for an idle agent's updates before its wake hook
/// counts as gone: longer than the hook waits between attempts of a wait
/// that keeps failing.
pub(super) const UNWATCHED_WAKE_DELAY: Duration = Duration::from_secs(3 * 60);

/// Which side of a wake a wait looks for: one to fall due, before its agent
/// is prompted, or the prompted agent to take what it was due.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum WakePhase {
    Arming,
    Prompted,
}

impl WakePhase {
    /// The phase of a wait that returns once whether a wake is due matches
    /// `due`.
    fn waiting_for(due: bool) -> Self {
        match due {
            true => Self::Arming,
            false => Self::Prompted,
        }
    }
}

impl Manager {
    /// Return once whether the space's agent is idle with settled
    /// undelivered messages that wake it or queued updates matches `due`, so
    /// a launcher can prompt an agent that has no hook to wake it, then wait
    /// for it to take them. An outdated wrapper, which could not read the
    /// updates, hears of no due wake. With `hooked`, that execution's agent has
    /// a hook that wakes it, so it is due only while the hook cannot, as
    /// [`Self::hook_cannot_wake`] says.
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
            // Closed channels only disable their wake; the poll interval
            // still rechecks.
            tokio::select! {
                Ok(()) = messages.changed() => {}
                Ok(()) = queued.changed() => {}
                Ok(()) = changed.changed() => {}
                () = self.agents.settle_clock().wait_out(hold) => {}
                () = tokio::time::sleep(POLL_INTERVAL) => {}
            }
        }
    }

    /// Whether the idle agent of `space` is due a wake, as
    /// [`Self::wait_agent_wake`] waits for one.
    pub(crate) async fn wake_due(
        &self,
        space: &Space,
        hooked: Option<&ExecutionId>,
    ) -> Result<bool> {
        let (is_due, _) = self.read_wake(space, hooked, WakePhase::Arming).await?;
        Ok(is_due)
    }

    /// Whether the agent of `space` is due a wake in `phase`, and how long
    /// its messages still settle, which no signal announces.
    async fn read_wake(
        &self,
        space: &Space,
        hooked: Option<&ExecutionId>,
        phase: WakePhase,
    ) -> Result<(bool, Option<Duration>)> {
        // One reading decides both.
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

    /// Whether messages that wake an idle agent or queued updates wait for
    /// the space's agent, unless [`Agents::wakes_held`] holds them back.
    /// While cleanup or an item change holds the item claims of the spaces
    /// whose activity it receives, only messages count, as in a hook
    /// delivery.
    ///
    /// [`Agents::wakes_held`]: shoal_agents::Agents::wakes_held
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

    /// Whether messages that wake an idle agent or queued updates are
    /// recorded for the space's agent, read without the item claims, so a
    /// caller holding them, as cleanup does, sees every update their holders
    /// queued.
    pub(crate) async fn agent_updates_recorded(&self, id: &SpaceId) -> Result<bool> {
        let space = self.spaces.space(&SpaceSelector::id(id)).await?;
        if self.agents.unread_messages(id).await?.wakes {
            return Ok(true);
        }
        self.links.updates_recorded(self, &space).await
    }

    /// Whether updates make a wake due for the agent of `space`. Only
    /// arming a wake waits for them to be deliverable: once prompted, the
    /// agent stays due while they are recorded, so a gate cleanup takes
    /// meanwhile cannot end that wait and prompt it again.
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

    /// Whether the idle agent of `space` is due a wake: `messages_due`, or
    /// updates as [`Self::wake_updates_due`] counts them in `phase`, the
    /// hook of the agent the `hooked` execution runs cannot wake it, and
    /// its turn retry holds back no wake.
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

    /// Whether the agent of the space `id` is idle and the hook of the
    /// agent the `hooked` execution runs cannot wake it.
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

    /// Whether the hook that wakes the agent `execution` runs in the
    /// space `id`, `idle` as its status says, cannot: the agent waits at
    /// the empty prompt it opened its session at, where no turn has ended
    /// to run the hook; an interrupt ended its last turn, after which the
    /// hook does not run; or the agent has idled and no wait for the
    /// space's updates has run for [`UNWATCHED_WAKE_DELAY`], so the hook
    /// has ended or cannot wait. A turn that ran that long without a
    /// delivery leaves no wait behind it either, so the hook starting as it
    /// ends gets the delay too.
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

/// Whether unread messages, of which one `wakes` the agent and which settle
/// after `hold`, make a wake due. Settling only delays arming a wake: once
/// prompted, the agent stays due until it takes them or starts a turn, so
/// a message arriving meanwhile cannot end that wait and prompt it again.
fn wake_messages_due(wakes: bool, hold: Option<Duration>, phase: WakePhase) -> bool {
    wakes && (hold.is_none() || phase == WakePhase::Prompted)
}

/// Whether the agent `idle` reports idle has idled for `delay`.
fn idled_for(idle: &AgentStatus, delay: Duration) -> bool {
    UnixTime::now().duration_since(idle.since) >= delay
}

#[cfg(test)]
mod tests;
