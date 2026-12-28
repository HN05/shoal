//! Telling a coordinator of the updates that wait for a turn whose end the
//! daemon may never hear of. No hook reports the turns of an ACP agent. A
//! wrapper from before it relayed its reports loses them once outdated, and any
//! outdated wrapper holds a turn open for an answer it cannot read. The protocol
//! does not tell the two apart, so both alert, like a turn that goes on.
use std::collections::HashMap;

use anyhow::Result;
use shoal_daemon_base::alerts::AlertKind;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::{space_names::SpaceSelector, state::AgentState};
use shoal_store::State;

use super::Outdated;
use crate::{
    Agents,
    agents::{self, Launch},
    daemon::Daemon,
    failed_wakes::GRACE,
    follow_ups::FollowUps,
    log,
    model::Space,
    queue::wake::UpdateCheck,
    time::UnixTime,
    turn_state,
};

/// The unseen turns that updates wait for.
#[derive(Debug, Default)]
pub(super) struct UnseenTurns(HashMap<ExecutionId, Wait>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wait {
    Since(UnixTime),
    /// The coordinator heard.
    Told,
}

impl UnseenTurns {
    /// Whether updates have waited for the turn of `id` through [`GRACE`] at
    /// `now`, when they still do, and nobody heard.
    fn lasts(&mut self, id: &ExecutionId, now: UnixTime) -> bool {
        match *self.0.entry(id.clone()).or_insert(Wait::Since(now)) {
            Wait::Since(since) => now.duration_since(since) >= GRACE,
            Wait::Told => false,
        }
    }
}

impl Agents {
    /// Alerts once of each unseen turn that updates have waited for long
    /// enough at `now`.
    pub(super) async fn tell_unseen_turns(
        &self,
        daemon: &dyn Daemon,
        unseen: &mut UnseenTurns,
        now: UnixTime,
    ) {
        let mut outdated = self.outdated_wrappers().await;
        let state = self.store.state();
        outdated.retain(|outdated| in_turn(&state, &outdated.space));
        (unseen.0).retain(|id, _| outdated.iter().any(|outdated| outdated.execution == *id));
        for outdated in outdated {
            if let Err(error) = self.tell_unseen_turn(daemon, unseen, &outdated, now).await {
                log!("unseen turn of space {}: {error:#}", outdated.space);
            }
        }
    }

    async fn tell_unseen_turn(
        &self,
        daemon: &dyn Daemon,
        unseen: &mut UnseenTurns,
        outdated: &Outdated,
        now: UnixTime,
    ) -> Result<()> {
        let (id, execution) = (&outdated.space, &outdated.execution);
        let space = daemon.spaces().space_by_id(id).await?;
        let settings = daemon.settings().space_settings(&space).await?;
        let launch = agents::agent_integration(&settings, &outdated.agent).launch();
        if !matches!(launch, Launch::Acp) {
            return Ok(());
        }
        let updates = daemon.links().check_updates(&SpaceSelector::id(id)).await?;
        if updates != UpdateCheck::Ready || self.restart_recorded(id)? {
            (unseen.0).retain(|id, wait| id != execution || *wait == Wait::Told);
            return Ok(());
        }
        if unseen.lasts(execution, now) {
            self.alert_unseen_turn(daemon, space).await?;
            unseen.0.insert(execution.clone(), Wait::Told);
        }
        Ok(())
    }

    async fn alert_unseen_turn(&self, daemon: &dyn Daemon, space: Space) -> Result<()> {
        let remedy = self.remedy(daemon, &space).await?;
        let message = format!(
            "{} has updates waiting, but its wrapper runs an earlier Shoal release, so Shoal cannot see whether its agent's turn ended. {remedy}",
            space.label()
        );
        let alerting = self.alerting().await;
        let follow_ups = (self.store)
            .write(move |tx| {
                if !in_turn(&tx.state(), &space.id) {
                    return Ok(FollowUps::default());
                }
                let about = (&space.name, &space.id);
                alerting.notify_space(tx, about, AlertKind::RecoveryBlocked, message)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }
}

/// Whether the agent of the space `id` last reported a turn that has not ended.
fn in_turn(state: &State, id: &SpaceId) -> bool {
    turn_state::current(state, id).is_some_and(|status| status.state != AgentState::Idle)
}

#[cfg(test)]
mod tests;
