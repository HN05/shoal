use std::time::Duration;

use anyhow::Result;
use shoal_core::agent_tiers::{Candidate, Limited, switch_candidates, switch_profile};
use shoal_daemon_base::alerts::AlertKind;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::ServiceLimit;

use crate::Agents;
use crate::config::Effective;
use crate::config::modes::ModeName;
use crate::daemon::Daemon;
use crate::model::Space;
use crate::state::TurnFailure;
use crate::time::UnixTime;
use crate::turn_retry::RESET_MARGIN;
use crate::turn_retry::store::Recorded;

/// A short rate limit lifts within minutes, which the turn retry waits out.
pub const USAGE_LIMIT_AFTER: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageLimit {
    pub until: Option<UnixTime>,
}

/// The retry is due just past the limit's end when its key or reset is known.
pub fn usage_limit(
    recorded: &Recorded,
    met: Option<ServiceLimit>,
    now: UnixTime,
) -> Option<UsageLimit> {
    let retry = &recorded.retry;
    if recorded.delivered || retry.failure != TurnFailure::RateLimited {
        return None;
    }
    let known = retry.limit.is_some() || retry.resets_at.is_some();
    let until = Some(retry.due_at - RESET_MARGIN).filter(|until| known && *until > now);
    let far = until.is_some_and(|until| until >= now + USAGE_LIMIT_AFTER);
    (met == Some(ServiceLimit::Exhausted) || far).then_some(UsageLimit { until })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switched {
    Unlimited,
    Switched,
    Waits(UsageLimit),
}

impl Agents {
    /// The switch is recorded, as the space's conversion, before its retry
    /// goes.
    pub(crate) async fn switch_limited_agent(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        (execution, agent): (&ExecutionId, &Agent),
        user_waits: bool,
    ) -> Result<Switched> {
        let now = UnixTime::now();
        let Some(limit) = self.waited_usage_limit(space, execution, now) else {
            return Ok(Switched::Unlimited);
        };
        let settings = daemon.settings().space_settings(space).await?;
        let limited = Limited {
            until: limit.until,
            now,
            user_waits,
        };
        let parent = self.agent_above(daemon, &space.id).await?;
        let running = (agent, parent.as_ref());
        let Some(to) = self.switch_target(&settings, space, running, &limited) else {
            return Ok(Switched::Waits(limit));
        };
        let note = switch_note(agent, &to.agent, limit);
        let switching = (to.agent.clone(), to.continues);
        daemon
            .conversions()
            .switch_profile(&space.id, switching, note)
            .await?;
        let id = space.id.clone();
        (self.store)
            .write(move |tx| {
                crate::turn_retry::cancel(tx, &id);
                Ok(())
            })
            .await?;
        let told = switch_alert(&space.label(), agent, &to.agent, limit);
        let alerts = daemon.alerts();
        alerts
            .notify_space(&space.name, &space.id, AlertKind::AgentSwitched, told)
            .await;
        crate::log!("{} switched {agent} → {}", space.name, to.agent);
        Ok(Switched::Switched)
    }

    /// Failures only log, since the alert stays queued.
    pub(crate) async fn switch_on_wake(&self, daemon: &dyn Daemon, id: &SpaceId, from_user: bool) {
        let Some((execution, agent)) = self.limited_turn(id).await else {
            return;
        };
        let switched = async {
            let space = daemon.spaces().space_by_id(id).await?;
            let switched =
                (self.switch_limited_agent(daemon, &space, (&execution, &agent), from_user))
                    .await?;
            if let (Switched::Waits(limit), true) = (switched, from_user) {
                self.hold_user_messages(daemon, &space, &agent, limit).await;
            }
            anyhow::Ok(())
        };
        if let Err(error) = switched.await {
            crate::log!("switch the agent of {id}: {error:#}");
        }
    }

    async fn limited_turn(&self, id: &SpaceId) -> Option<(ExecutionId, Agent)> {
        let recorded = crate::turn_retry::store::get(&self.store.state(), id)?;
        let agent = self.agent_name(&recorded.execution).await?;
        Some((recorded.execution, agent))
    }

    async fn hold_user_messages(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        agent: &Agent,
        limit: UsageLimit,
    ) {
        if !self.user_holds.hold(&space.id) {
            return;
        }
        let told = format!(
            "{} waits for {agent}'s usage limit{}; your message reaches it then",
            space.label(),
            until_text(limit)
        );
        let alerts = daemon.alerts();
        alerts.notify(None, AlertKind::AgentLimited, told).await;
    }

    /// Failures only log, since the retry waits regardless.
    pub(crate) async fn switch_after_limit(&self, daemon: &dyn Daemon, execution: &ExecutionId) {
        let state = self.store.state();
        let Some(recorded) = shoal_store::executions::get(&state, execution) else {
            return;
        };
        let space_id = recorded.space_id.clone();
        let Some(agent) = self.agent_name(execution).await else {
            return;
        };
        let switched = async {
            let space = daemon.spaces().space_by_id(&space_id).await?;
            (self.switch_limited_agent(daemon, &space, (execution, &agent), false)).await
        };
        if let Err(error) = switched.await {
            crate::log!("switch the agent of execution {execution}: {error:#}");
        }
    }

    fn waited_usage_limit(
        &self,
        space: &Space,
        execution: &ExecutionId,
        now: UnixTime,
    ) -> Option<UsageLimit> {
        let recorded = crate::turn_retry::store::get(&self.store.state(), &space.id)?;
        let met = self.standing_limit(execution, now).map(|met| met.limit);
        usage_limit(&recorded, met, now)
    }

    fn switch_target(
        &self,
        settings: &Effective,
        space: &Space,
        (agent, parent): (&Agent, Option<&Agent>),
        limited: &Limited,
    ) -> Option<Candidate> {
        // As the conversion that carries the switch out restarts the agent.
        let mode = (space.mode.clone()).unwrap_or_else(|| match space.worktree() {
            Some(_) => ModeName::DEFAULT,
            None => ModeName::CHAT,
        });
        let own = crate::agent_settings::get(&self.store.state(), &space.id);
        let choice = settings.agent_choice(&mode, &own, parent);
        let harness = |agent: &Agent| settings.harness(agent).map(str::to_owned);
        let candidates = switch_candidates(&choice, agent, &harness);
        let available = |agent: &Agent| {
            shoal_core::agents::ensure_known(agent, settings).is_ok()
                && !self.failed_profiles.failed(agent, limited.now)
                && !self.usage_limited(settings, (agent, None), limited.now)
        };
        switch_profile(&candidates, &available, limited, choice.switch_after)
    }
}

fn switch_note(from: &Agent, to: &Agent, limit: UsageLimit) -> String {
    format!(
        "Shoal moved this work from {from} to {to}: {from} ran out of usage{}.",
        until_text(limit)
    )
}

fn switch_alert(label: &str, from: &Agent, to: &Agent, limit: UsageLimit) -> String {
    format!(
        "{label} switched {from} → {to}: usage limit{}",
        until_text(limit)
    )
}

fn until_text(limit: UsageLimit) -> String {
    (limit.until)
        .map(|until| format!(" until {}", until.local_minutes()))
        .unwrap_or_default()
}

/// A daemon restart forgets them, so such a message then wakes the agent.
#[derive(Default)]
pub struct UserHolds(std::sync::Mutex<std::collections::HashSet<SpaceId>>);

impl UserHolds {
    fn hold(&self, id: &SpaceId) -> bool {
        self.0.lock().unwrap().insert(id.clone())
    }

    pub fn holds(&self, id: &SpaceId) -> bool {
        self.0.lock().unwrap().contains(id)
    }

    pub fn release(&self, id: &SpaceId) {
        self.0.lock().unwrap().remove(id);
    }
}

#[cfg(test)]
mod tests;
