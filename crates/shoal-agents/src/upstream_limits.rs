//! The limits live only in memory: the proxy lives and dies with the wrapper,
//! which reports them again.
use std::{collections::HashMap, fmt::Display, time::Duration};

use shoal_store::State;

use crate::time::UnixTime;
use anyhow::Result;
use shoal_core::paths::StateFiles as _;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::LimitKey;
use shoal_protocol::hub::upstream_limits::{LiftedBy, ReportedLift};
use shoal_protocol::space_names::SpaceSelector;

use crate::Agents;
use crate::daemon::Daemon;
use crate::executions::execution_agent;
use crate::follow_ups::FollowUps;
use crate::log;
use crate::model::HeldBy;
pub use shoal_protocol::executions::UpstreamLimit;

pub mod accounts;
pub mod elsewhere;
pub mod holds;
pub mod probes;
pub mod probing;
pub mod sharing;
pub mod standing;

use standing::{Key, Limits, Met, Route};

/// So a new agent does not run into it at once, and one finds out soon after it
/// lifted.
pub const UNNAMED_LIMIT_FOR: Duration = Duration::from_secs(15 * 60);

pub struct QueuedSender {
    pub entry: QueueEntryId,
    pub execution: Option<ExecutionId>,
    pub tool: Agent,
    pub model: Option<String>,
    pub route: shoal_core::proxy::Route,
    pub key: Option<shoal_core::value::Value>,
}

impl Agents {
    pub async fn report_upstream_limit(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: ExecutionId,
        limit: Option<UpstreamLimit>,
    ) -> Result<()> {
        daemon.spaces().select_space_id(selector).await?;
        match limit {
            Some(limit) => self.keep_upstream_limit(daemon, execution, limit).await?,
            None => self.forget_upstream_limit(&execution, "its proxy is replaced or gone"),
        }
        self.follow_up(daemon, FollowUps::wake_queue()).await;
        Ok(())
    }

    /// The agent that met the limit may have stopped since.
    pub async fn report_upstream_answered(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: ExecutionId,
        key: LimitKey,
    ) -> Result<()> {
        daemon.spaces().select_space_id(selector).await?;
        let tool = self.execution_tool(&execution).await?;
        let Some(key) = Key::of(key, tool.clone()) else {
            return Ok(());
        };
        (self.upstream_limits.lock().unwrap()).learn_account(tool.as_ref(), &key);
        let why = format!("the upstream answered execution {execution}");
        let found = ReportedLift {
            at: UnixTime::now(),
            by: LiftedBy::Answer,
        };
        self.lift_upstream_limit(daemon, &key, why, Some(found))
            .await;
        Ok(())
    }

    /// A retry's wait outlasts the limits in memory, so it lifts whether or not
    /// one stood. A lift this machine `found` goes to the hub's other machines
    /// too.
    pub(crate) async fn lift_upstream_limit(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        key: &Key,
        why: impl Display,
        found: Option<ReportedLift>,
    ) {
        let now = UnixTime::now();
        let lifted = self.change_upstream_limits(now, |limits| limits.lift(key, found, now));
        self.forget_refused_requests(key).await;
        self.lift_limited_retries(daemon, key).await;
        if lifted.is_empty() {
            return;
        }
        for (reporter, met) in lifted {
            log!("{} lifted: {why}", Reported(&reporter, key, met));
        }
        self.follow_up(daemon, FollowUps::wake_queue()).await;
    }

    async fn forget_refused_requests(&self, key: &Key) {
        let Some(key) = key.limit_key() else {
            return;
        };
        let dir = self.paths.refused_requests();
        let removed =
            tokio::task::spawn_blocking(move || shoal_core::proxy::refused::remove_key(&dir, &key));
        if let Ok(Err(error)) = removed.await {
            log!("forget the refused requests of a lifted upstream limit: {error:#}");
        }
    }

    async fn keep_upstream_limit(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        execution: ExecutionId,
        limit: UpstreamLimit,
    ) -> Result<()> {
        let tool = self.execution_tool(&execution).await?;
        self.forget_gone_upstream_limits().await?;
        let now = UnixTime::now();
        let met = Met::of(&limit, now, UNNAMED_LIMIT_FOR);
        let Some(key) = Key::of(limit.key, tool.clone()) else {
            log!("upstream limit of execution {execution}, which runs no known tool, ignored");
            return Ok(());
        };
        let changed = self.change_upstream_limits(now, |limits| {
            limits.refused(&key, now, limit.retry_at);
            limits.keep(&execution, tool.as_ref(), key.clone(), met, now)
        });
        if changed {
            log!("{}", Reported(&execution, &key, met));
        }
        self.hold_limited_retries(daemon, &execution, &key, met.until)
            .await;
        if met.limit == shoal_protocol::executions::ServiceLimit::Exhausted {
            self.switch_after_limit(daemon, &execution).await;
        }
        Ok(())
    }

    async fn forget_gone_upstream_limits(&self) -> Result<()> {
        let kept = self.upstream_limits.lock().unwrap().last_executions();
        let gone = gone_executions(&self.store.state(), kept);
        self.change_upstream_limits(UnixTime::now(), |limits| {
            for execution in &gone {
                limits.forget_execution(execution);
            }
        });
        Ok(())
    }

    pub(crate) fn change_upstream_limits<T>(
        &self,
        now: UnixTime,
        change: impl FnOnce(&mut Limits) -> T,
    ) -> T {
        let (changed, report) = {
            let mut limits = self.upstream_limits.lock().unwrap();
            let changed = change(&mut limits);
            (changed, limits.report(now))
        };
        self.shared_limits.report(report);
        changed
    }

    async fn execution_tool(&self, execution: &ExecutionId) -> Result<Option<Agent>> {
        let execution = execution.clone();
        Ok(execution_agent(&self.store.state(), &execution))
    }

    pub(crate) fn forget_upstream_limit(&self, execution: &ExecutionId, why: impl Display) {
        let forgotten =
            self.change_upstream_limits(UnixTime::now(), |limits| limits.forget(execution));
        for (key, met) in forgotten {
            log!("{} lifted: {why}", Reported(execution, &key, met));
        }
    }

    pub fn upstream_holds(
        &self,
        queued: Vec<QueuedSender>,
        now: UnixTime,
    ) -> HashMap<QueueEntryId, HeldBy> {
        let limits = self.upstream_limits.lock().unwrap();
        let standing = limits.standing(now);
        if standing.is_empty() {
            return HashMap::new();
        }
        (queued.into_iter())
            .filter_map(|queued| {
                let sends = sends(&limits, &queued);
                let (key, standing) = holds::holding(&sends, &standing)?;
                let next_probe = limits.next_probe(key, &standing.met);
                Some((queued.entry, holds::held_by(key, standing, next_probe)))
            })
            .collect()
    }

    /// A short rate limit does not count.
    pub fn usage_limited(
        &self,
        settings: &shoal_core::config::Effective,
        (agent, model): (&Agent, Option<String>),
        now: UnixTime,
    ) -> bool {
        let requested = shoal_protocol::agent::ModelChoice {
            model,
            effort: None,
        };
        let limits = self.upstream_limits.lock().unwrap();
        let sends = holds::Sends {
            last: None,
            account: limits.account(agent).cloned(),
            tool: agent.clone(),
            model: shoal_core::agents::resolve_model(settings, agent, requested).model,
            route: settings.proxy_route(agent),
        };
        holds::usage_limited(&sends, &limits.standing(now))
    }

    pub fn standing_limit(&self, execution: &ExecutionId, now: UnixTime) -> Option<Met> {
        let limits = self.upstream_limits.lock().unwrap();
        let key = limits.last(execution)?;
        limits
            .standing(now)
            .remove(key)
            .map(|standing| standing.met)
    }

    pub fn upstream_limit_stands(&self, now: UnixTime) -> bool {
        !self
            .upstream_limits
            .lock()
            .unwrap()
            .standing(now)
            .is_empty()
    }
}

fn sends(limits: &standing::Limits, queued: &QueuedSender) -> holds::Sends {
    holds::Sends {
        last: (queued.execution.as_ref()).and_then(|id| limits.last(id).cloned()),
        account: limits.account(&queued.tool).cloned(),
        tool: queued.tool.clone(),
        model: queued.model.clone(),
        route: queued.route.clone(),
    }
}

fn gone_executions(state: &State, executions: Vec<ExecutionId>) -> Vec<ExecutionId> {
    (executions.into_iter())
        .filter(|execution| crate::executions::records::get(state, execution).is_none())
        .collect()
}

/// Names the model and upstream, never the account.
struct Reported<'a>(&'a ExecutionId, &'a Key, Met);

impl Display for Reported<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self(execution, key, met) = self;
        let model = key.model.as_deref().unwrap_or("an unnamed model");
        let route = match &key.route {
            Route::Account(account) => format!("at {}", account.upstream),
            Route::Tool(tool) => format!("through {tool}'s own login"),
        };
        let api = met.api.map(|api| format!(" over {api}"));
        write!(
            f,
            "upstream limit {} until {} on {model} {route}{} reported by execution {execution}",
            met.limit,
            met.until.local_seconds(),
            api.unwrap_or_default()
        )
    }
}

#[cfg(test)]
mod tests;
