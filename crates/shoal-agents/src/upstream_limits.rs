//! The limits proxied agents' proxies found their upstreams under, as their
//! wrappers report them, keyed by where the refused requests went and the
//! model they named. They live only in memory: the proxy lives and dies
//! with the wrapper, which reports them again. The daemon log names each
//! limit reported and lifted, which nothing else keeps.
use std::{collections::HashMap, fmt::Display, time::Duration};

use crate::time::UnixTime;
use anyhow::Result;
use shoal_core::paths::StateFiles as _;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::LimitKey;
use shoal_protocol::space_names::SpaceSelector;

use crate::Agents;
use crate::daemon::Daemon;
use crate::executions::execution_agent;
use crate::follow_ups::FollowUps;
use crate::log;
use crate::model::HeldBy;
pub use shoal_protocol::executions::UpstreamLimit;

pub mod holds;
pub mod probes;
pub mod probing;
pub mod sharing;
pub mod standing;

use standing::{Key, Met, Route};

/// How long a limit whose upstream named no end stands after it was last
/// reported: a new agent does not run into it at once, and one finds out
/// soon after it lifted.
pub const UNNAMED_LIMIT_FOR: Duration = Duration::from_secs(15 * 60);

/// A queued agent, as what it would send its requests as reads it.
pub struct QueuedSender {
    pub entry: QueueEntryId,
    /// The stopped execution a restore restores.
    pub execution: Option<ExecutionId>,
    pub tool: Agent,
    /// The model it starts with, when it names one.
    pub model: Option<String>,
    pub route: shoal_core::proxy::Route,
    /// The key its tool's proxy sends its own upstream, which a probe of
    /// its limit sends too.
    pub key: Option<shoal_core::value::Value>,
}

impl Agents {
    /// Keep the limit the proxy of `execution` in space `selector` found
    /// its upstream under, or forget every one it reported once there is
    /// none, and let the queue decide again.
    pub async fn report_upstream_limit(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: ExecutionId,
        limit: Option<UpstreamLimit>,
    ) -> Result<()> {
        daemon.spaces().space(selector).await?;
        match limit {
            Some(limit) => self.keep_upstream_limit(execution, limit).await?,
            None => self.forget_upstream_limit(&execution, "its proxy is replaced or gone"),
        }
        self.follow_up(FollowUps::wake_queue());
        Ok(())
    }

    /// Lift the limits of `key` that any proxy reported, now that the
    /// upstream answered a request of that key from `execution`'s proxy:
    /// the queued agents of that key wait no longer for a limit another
    /// agent met, which may have stopped since.
    pub async fn report_upstream_answered(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: ExecutionId,
        key: LimitKey,
    ) -> Result<()> {
        daemon.spaces().space(selector).await?;
        let tool = self.execution_tool(&execution).await?;
        let Some(key) = Key::of(key, tool.clone()) else {
            return Ok(());
        };
        (self.upstream_limits.lock().unwrap()).learn_account(tool.as_ref(), &key);
        let why = format!("the upstream answered execution {execution}");
        self.lift_upstream_limit(&key, why).await;
        Ok(())
    }

    /// Lift the limits of `key` for `why`, forgetting the requests kept to
    /// probe it, retry the turns that wait for it, and let the queue decide
    /// again when one stood. A retry's wait outlasts the limits in memory,
    /// so it lifts whether or not one stood.
    async fn lift_upstream_limit(&self, key: &Key, why: impl Display) {
        let lifted = self.upstream_limits.lock().unwrap().lift(key);
        self.forget_refused_requests(key).await;
        self.lift_limited_retries(key).await;
        if lifted.is_empty() {
            return;
        }
        for (reporter, met) in lifted {
            log!("{} lifted: {why}", Reported(&reporter, key, met));
        }
        self.follow_up(FollowUps::wake_queue());
    }

    /// Remove the requests proxies kept of `key`, whose limit lifted.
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

    /// Keep `limit`, standing, for `execution`, holding the turn retries
    /// it holds, and log it when it changed.
    async fn keep_upstream_limit(
        &self,
        execution: ExecutionId,
        limit: UpstreamLimit,
    ) -> Result<()> {
        let tool = self.execution_tool(&execution).await?;
        self.forget_gone_upstream_limits().await?;
        let met = Met::of(&limit, UnixTime::now(), UNNAMED_LIMIT_FOR);
        let Some(key) = Key::of(limit.key, tool.clone()) else {
            log!("upstream limit of execution {execution}, which runs no known tool, ignored");
            return Ok(());
        };
        let changed = {
            let mut limits = self.upstream_limits.lock().unwrap();
            limits.refused(&key, UnixTime::now(), limit.retry_at);
            limits.keep(&execution, tool.as_ref(), key.clone(), met)
        };
        if changed {
            log!("{}", Reported(&execution, &key, met));
        }
        self.hold_limited_retries(&execution, &key, met.until).await;
        Ok(())
    }

    /// Forget the last limits of the executions whose records are gone,
    /// which no restore waits on, so they stay as many as the records.
    async fn forget_gone_upstream_limits(&self) -> Result<()> {
        let kept = self.upstream_limits.lock().unwrap().last_executions();
        let gone = (self.store)
            .read(move |db| gone_executions(db, kept))
            .await?;
        let mut limits = self.upstream_limits.lock().unwrap();
        for execution in &gone {
            limits.forget_execution(execution);
        }
        Ok(())
    }

    /// The tool `execution` runs, while its record lasts.
    async fn execution_tool(&self, execution: &ExecutionId) -> Result<Option<Agent>> {
        let execution = execution.clone();
        (self.store)
            .read(move |db| execution_agent(db, &execution))
            .await
    }

    /// Forget the limits `execution`'s proxy reported, if any, for `why`.
    pub(crate) fn forget_upstream_limit(&self, execution: &ExecutionId, why: impl Display) {
        let forgotten = self.upstream_limits.lock().unwrap().forget(execution);
        for (key, met) in forgotten {
            log!("{} lifted: {why}", Reported(execution, &key, met));
        }
    }

    /// What holds back each of `queued` that a limit standing at `now`
    /// holds, by its entry.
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
                let (key, met) = holds::holding(&sends, &standing)?;
                let next_probe = limits.next_probe(key, met);
                Some((queued.entry, holds::held_by(key, met, next_probe)))
            })
            .collect()
    }

    /// Whether any upstream limit stands at `now`.
    pub fn upstream_limit_stands(&self, now: UnixTime) -> bool {
        !self
            .upstream_limits
            .lock()
            .unwrap()
            .standing(now)
            .is_empty()
    }
}

/// What `queued` would send its requests as, by what `limits` learned.
fn sends(limits: &standing::Limits, queued: &QueuedSender) -> holds::Sends {
    holds::Sends {
        last: (queued.execution.as_ref()).and_then(|id| limits.last(id).cloned()),
        account: limits.account(&queued.tool).cloned(),
        tool: queued.tool.clone(),
        model: queued.model.clone(),
        route: queued.route.clone(),
    }
}

/// Those of `executions` whose records are gone.
fn gone_executions(
    db: &rusqlite::Connection,
    executions: Vec<ExecutionId>,
) -> Result<Vec<ExecutionId>> {
    let mut gone = Vec::new();
    for execution in executions {
        if crate::executions::records::get(db, &execution)?.is_none() {
            gone.push(execution);
        }
    }
    Ok(gone)
}

/// A limit of `key`, by the execution whose proxy reported it, as the
/// daemon log names it: by its model and upstream, never its account.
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
