//! Probing the standing upstream limits that hold queued agents. Each pass
//! chooses, for each key, the request kept by the held restore the queue
//! would start first, and sends it once the key's probe is due.
//! [`super::probes`] decides when that is.
use std::{collections::HashMap, fmt::Display, sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
use shoal_core::paths::StateFiles as _;
use shoal_core::proxy::refused;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::executions::ServiceLimit;
use shoal_proxy::{Probed, StoredRequest};

use super::standing::{Key, Met, Route};
use super::{QueuedSender, UNNAMED_LIMIT_FOR, gone_executions};
use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use crate::time::UnixTime;

/// How often the daemon looks for a probe that is due.
const PASS_EVERY: Duration = Duration::from_secs(60);

/// A probe a pass chose: the key it tries, the execution whose kept
/// request it sends, and the key that execution's proxy sends.
struct Chosen {
    key: Key,
    execution: ExecutionId,
    proxy_key: shoal_core::value::Value,
}

/// Probe the standing limits as their probes come due.
pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    loop {
        let due = {
            let _operation = agents.gates.operation().await;
            let due = agents.due_probes(&*daemon, UnixTime::now());
            agents.slow_record.pass("upstream probes", due).await
        };
        // A probe waits on the upstream, which no daemon stop waits for.
        match due {
            Ok(due) => {
                for chosen in due {
                    agents.probe(chosen).await;
                }
            }
            Err(error) => log!("upstream probes: {error:#}"),
        }
        tokio::time::sleep(PASS_EVERY).await;
    }
}

impl Agents {
    /// The probes due at `now`, once the requests kept for limits that
    /// lifted or executions that are gone are forgotten.
    async fn due_probes(&self, daemon: &dyn Daemon, now: UnixTime) -> Result<Vec<Chosen>> {
        self.forget_lapsed_upstream_limits(now).await;
        self.forget_gone_refused_requests().await?;
        let chosen = self.choose_probes(daemon, now).await?;
        let limits = self.upstream_limits.lock().unwrap();
        let standing = limits.standing(now);
        Ok((chosen.into_iter())
            .filter(|chosen| {
                (standing.get(&chosen.key))
                    .and_then(|met| limits.next_probe(&chosen.key, met))
                    .is_some_and(|next| next <= now)
            })
            .collect())
    }

    /// Forget the requests kept for the limits that no longer stand at
    /// `now`, which their named end lifted.
    async fn forget_lapsed_upstream_limits(&self, now: UnixTime) {
        let lapsed = self.upstream_limits.lock().unwrap().forget_lapsed(now);
        for key in lapsed {
            self.forget_refused_requests(&key).await;
        }
    }

    /// Remove the requests kept by executions whose records are gone.
    async fn forget_gone_refused_requests(&self) -> Result<()> {
        let dir = self.paths.refused_requests();
        let listed = dir.clone();
        let kept = tokio::task::spawn_blocking(move || refused::executions(&listed)).await??;
        if kept.is_empty() {
            return Ok(());
        }
        let gone = (self.store)
            .read(move |db| gone_executions(db, kept))
            .await?;
        tokio::task::spawn_blocking(move || {
            for execution in gone {
                refused::remove_execution(&dir, &execution)?;
            }
            anyhow::Ok(())
        })
        .await?
    }

    /// For each key whose limit holds a queued restore, the first such
    /// restore in queue order whose agent's proxy kept a request of the
    /// key, which the limits note as the key's probe request.
    async fn choose_probes(&self, daemon: &dyn Daemon, now: UnixTime) -> Result<Vec<Chosen>> {
        let candidates = match self.upstream_limit_stands(now) {
            true => self.held_restores(self.ranked_senders(daemon).await?, now),
            false => Vec::new(),
        };
        let dir = self.paths.refused_requests();
        let chosen = tokio::task::spawn_blocking(move || first_kept(&dir, candidates)).await?;
        let requests = (chosen.iter())
            .map(|chosen| (chosen.key.clone(), chosen.execution.clone()))
            .collect();
        (self.upstream_limits.lock().unwrap()).choose_probe_requests(requests);
        Ok(chosen)
    }

    /// The restores of `senders`, in their order, that a limit of a key
    /// with an account holds at `now`, each with that key.
    fn held_restores(&self, senders: Vec<QueuedSender>, now: UnixTime) -> Vec<Chosen> {
        let limits = self.upstream_limits.lock().unwrap();
        let standing = limits.standing(now);
        (senders.iter())
            .filter_map(|queued| {
                let (key, _) = super::holds::holding(&super::sends(&limits, queued), &standing)?;
                let account = matches!(key.route, Route::Account(_));
                Some(Chosen {
                    key: key.clone(),
                    execution: queued.execution.clone().filter(|_| account)?,
                    proxy_key: queued.key.clone()?,
                })
            })
            .collect()
    }

    /// Send the request `chosen` names to its key's upstream, and act on
    /// what the upstream did with it.
    async fn probe(&self, chosen: Chosen) {
        let now = UnixTime::now();
        // A probe that cannot go counts too, so it waits for the next one.
        (self.upstream_limits.lock().unwrap()).probed(&chosen.key, now);
        match self.send_probe(&chosen).await {
            Ok(probed) => self.probed(&chosen, probed, now).await,
            Err(error) => log!("{} not sent: {error:#}", Probe(&chosen)),
        }
    }

    /// What the upstream did with the request `chosen` names, sent with
    /// its proxy's key.
    async fn send_probe(&self, chosen: &Chosen) -> Result<Probed> {
        let Route::Account(account) = &chosen.key.route else {
            anyhow::bail!("only a proxy with its own key is probed");
        };
        let key = (self.config.values())
            .resolve("the proxy's key", &chosen.proxy_key)
            .await?;
        ensure!(
            shoal_core::accounts::fingerprint(&key) == account.account,
            "the proxy's key names another account than the limit's"
        );
        let upstream = shoal_proxy::Upstream::parse(&account.upstream)?.with_key(&key)?;
        let request = self.kept_request(chosen).await?;
        Ok(shoal_proxy::probe(&upstream, &request).await)
    }

    /// The request `chosen` names, as its proxy kept it.
    async fn kept_request(&self, chosen: &Chosen) -> Result<StoredRequest> {
        let (dir, execution) = (self.paths.refused_requests(), chosen.execution.clone());
        let key = chosen
            .key
            .limit_key()
            .context("the limit names no account")?;
        tokio::task::spawn_blocking(move || refused::read(&dir, &execution, &key))
            .await??
            .context("its request is no longer kept")
    }

    /// Act on `probed`, the outcome at `now` of the probe `chosen`: an
    /// answer lifts the limit, a limit's refusal keeps it standing until
    /// the end it names, and any other failure changes nothing.
    async fn probed(&self, chosen: &Chosen, probed: Probed, now: UnixTime) {
        match probed {
            Probed::Answered => {
                let why = format!("{} got an answer", Probe(chosen));
                self.lift_upstream_limit(&chosen.key, why).await;
            }
            Probed::Limited {
                failure,
                wait,
                retry_after,
            } => self.keep_probed_limit(chosen, failure, wait, retry_after, now),
            Probed::Failed(failure) => log!("{} failed: {failure:?}", Probe(chosen)),
        }
    }

    /// Keep the limit standing that refused the probe `chosen` at `now`
    /// for `failure`, until `wait` when the upstream named when, and note
    /// the wait its `Retry-After` asked for.
    fn keep_probed_limit(
        &self,
        chosen: &Chosen,
        failure: shoal_proxy::Failure,
        wait: Option<Duration>,
        retry_after: Option<Duration>,
        now: UnixTime,
    ) {
        let met = self.refusal(chosen, failure, wait, now);
        {
            let mut limits = self.upstream_limits.lock().unwrap();
            limits.refused(&chosen.key, now, retry_after.map(|wait| now + wait));
            limits.keep(&chosen.execution, None, chosen.key.clone(), met);
        }
        let until = met.until.local_seconds();
        log!("{} refused until {until}", Probe(chosen));
        self.follow_up(crate::follow_ups::FollowUps::wake_queue());
    }

    /// The limit a probe of `chosen` met at `now`: refused for `failure`,
    /// for `wait` when the upstream named when, over the API the limit met
    /// before.
    fn refusal(
        &self,
        chosen: &Chosen,
        failure: shoal_proxy::Failure,
        wait: Option<Duration>,
        now: UnixTime,
    ) -> Met {
        let limits = self.upstream_limits.lock().unwrap();
        let api = (limits.standing(now).get(&chosen.key)).and_then(|met| met.api);
        Met {
            limit: match failure {
                shoal_proxy::Failure::Exhausted => ServiceLimit::Exhausted,
                _ => ServiceLimit::RateLimited,
            },
            until: now + wait.unwrap_or(UNNAMED_LIMIT_FOR),
            api,
        }
    }
}

/// The first of `candidates`, in order, for each key, whose execution
/// kept a request of that key in `dir`.
fn first_kept(dir: &std::path::Path, candidates: Vec<Chosen>) -> Vec<Chosen> {
    let mut chosen: HashMap<Key, Chosen> = HashMap::new();
    for candidate in candidates {
        let Some(key) = candidate.key.limit_key() else {
            continue;
        };
        if !chosen.contains_key(&candidate.key) && refused::kept(dir, &candidate.execution, &key) {
            chosen.insert(candidate.key.clone(), candidate);
        }
    }
    chosen.into_values().collect()
}

/// A probe, as the daemon log names it: by its key's model and upstream,
/// never its account, and the execution whose request it sends.
struct Probe<'a>(&'a Chosen);

impl Display for Probe<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Chosen { key, execution, .. } = self.0;
        let model = key.model.as_deref().unwrap_or("an unnamed model");
        let upstream = key.upstream().unwrap_or("its own upstream");
        write!(
            f,
            "probe of the upstream limit on {model} at {upstream} with execution {execution}'s request"
        )
    }
}

#[cfg(test)]
mod tests;
