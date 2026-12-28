//! Telling an idle agent's coordinator that its updates wait and its wrapper
//! cannot wake it. A wrapper tries a failed wake again, and a daemon restart
//! alone fails one, so the alert waits until updates outlast the failure.
use std::{collections::HashMap, sync::Arc, time::Duration};

use anyhow::Result;
use shoal_daemon_base::alerts::AlertKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{events::SpaceEvent, space_names::SpaceSelector};

use crate::{
    Agents,
    daemon::Daemon,
    follow_ups::FollowUps,
    log,
    model::Space,
    queue::wake::UpdateCheck,
    replacements::Replacement,
    time::UnixTime,
    turn_state::{self, Idle},
};

const SWEEP_INTERVAL: Duration = Duration::from_secs(30);

/// Longer than a wrapper waits between attempts, so several failed.
pub(crate) const GRACE: Duration = Duration::from_secs(5 * 60);

pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    let mut waiting = Waiting::default();
    loop {
        tokio::time::sleep(SWEEP_INTERVAL).await;
        let _operation = agents.gates.operation().await;
        let told = agents.tell_failed_wakes(&*daemon, &mut waiting, UnixTime::now());
        agents.slow_record.pass("failed wakes", told).await;
    }
}

/// Since when updates wait for each idle agent whose wake failed, with the
/// turn it idles in.
#[derive(Debug, Default)]
pub struct Waiting(HashMap<SpaceId, (i64, UnixTime)>);

impl Waiting {
    /// Whether updates have waited for `idle` through [`GRACE`] at `now`,
    /// when they still do.
    fn lasts(&mut self, idle: &Idle, now: UnixTime) -> bool {
        let since = self.0.entry(idle.space.clone()).or_insert((idle.turn, now));
        if since.0 != idle.turn {
            *since = (idle.turn, now);
        }
        now.duration_since(since.1) >= GRACE
    }
}

impl Agents {
    /// Records that the wrapper of the idle agent of the space `selector`
    /// names failed to wake it with `error`, until its next turn.
    pub async fn note_failed_wake(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        error: &str,
    ) -> Result<()> {
        let id = daemon.spaces().space(selector).await?.id;
        self.record_failed_wake(id, error).await
    }

    /// Records that the wake of the idle agent of the space `id` failed with
    /// `error`, as [`Self::note_failed_wake`] does. The space log gets the
    /// first failure of an idle stretch.
    pub(crate) async fn record_failed_wake(&self, id: SpaceId, error: &str) -> Result<()> {
        let error =
            shoal_text::cut_middle(&error.replace(char::is_control, " "), ERROR_BYTES).into_owned();
        self.store
            .write(move |tx| {
                if turn_state::store::fail_wake(tx, &id, error.clone()) {
                    return Ok(());
                }
                let event = SpaceEvent::WakeFailed;
                shoal_store::journal::append_caused(tx, &id, event, None, Some(&error))
            })
            .await
    }

    /// Alerts, once per idle stretch, of each agent whose wake failed and
    /// whose updates have waited long enough at `now`.
    pub async fn tell_failed_wakes(
        &self,
        daemon: &dyn Daemon,
        waiting: &mut Waiting,
        now: UnixTime,
    ) {
        let failed = turn_state::untold_failed_wakes(&self.store.state());
        (waiting.0).retain(|id, _| failed.iter().any(|(idle, _)| idle.space == *id));
        for (idle, error) in failed {
            if let Err(error) = self
                .tell_if_lasting(daemon, waiting, &idle, &error, now)
                .await
            {
                log!("failed wake of space {}: {error:#}", idle.space);
            }
        }
    }

    async fn tell_if_lasting(
        &self,
        daemon: &dyn Daemon,
        waiting: &mut Waiting,
        idle: &Idle,
        error: &str,
        now: UnixTime,
    ) -> Result<()> {
        let selector = SpaceSelector::id(&idle.space);
        if daemon.links().check_updates(&selector).await? != UpdateCheck::Ready
            || self.restart_recorded(&idle.space)?
            || self.user_may_type(daemon, &idle.space).await?
        {
            waiting.0.remove(&idle.space);
            return Ok(());
        }
        if !waiting.lasts(idle, now) {
            return Ok(());
        }
        let space = daemon.spaces().space_by_id(&idle.space).await?;
        let remedy = self.remedy(daemon, &space).await?;
        let message = format!(
            "{} has updates waiting, but Shoal cannot wake its agent: {error}. {remedy}",
            space.label()
        );
        let (alerting, turn) = (self.alerting().await, idle.turn);
        let follow_ups = (self.store)
            .write(move |tx| {
                if !turn_state::idle_in(&tx.state(), &space.id, turn)
                    || !turn_state::store::tell_failed_wake(tx, &space.id)
                {
                    return Ok(FollowUps::default());
                }
                let about = (&space.name, &space.id);
                alerting.notify_space(tx, about, AlertKind::RecoveryBlocked, message)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// How to have the agent of `space` read its updates, and what that ends.
    pub(crate) async fn remedy(&self, daemon: &dyn Daemon, space: &Space) -> Result<String> {
        let agent = (self.executions)
            .with_agents(|agents| {
                (agents.iter())
                    .find(|(_, agent)| agent.workspace_id == space.id)
                    .map(|(id, agent)| (id.clone(), agent.tracked().name, agent.resumable()))
            })
            .await;
        let (replacement, works) = match agent {
            Some((id, name, resumable)) => (
                self.replacement(daemon, space, (&name, resumable)).await?,
                (self.agent_turns().await?.get(&id)).is_some_and(|turn| !turn.idle()),
            ),
            None => (Replacement::Unavailable, false),
        };
        let shown = self.shown_space(&space.id);
        let command = match replacement {
            Replacement::Restart => {
                format!("Run `shoal restart {shown}` to restart it with them.")
            }
            Replacement::Relaunch => format!(
                "Run `shoal stop {shown}` and then `shoal resume {shown}` to start it again with them."
            ),
            Replacement::Unavailable => {
                return Ok(format!(
                    "Shoal has no command to resume its session. Run `shoal attach {shown}` and send it a message, which delivers them."
                ));
            }
        };
        Ok(match works {
            true => format!("{command} That stops the work it still runs."),
            false => command,
        })
    }
}

/// Leaves the alert room for its command.
const ERROR_BYTES: usize = 1024;

#[cfg(test)]
pub(crate) mod tests;
