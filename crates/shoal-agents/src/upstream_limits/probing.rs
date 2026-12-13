//! Probing the standing upstream limits that hold queued agents. Each pass
//! chooses, for each key, the request kept by the held restore the queue
//! would start first, and sends it once the key's probe is due.
//! [`super::probes`] decides when that is.
use std::{fmt::Display, sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
use shoal_core::paths::StateFiles as _;
use shoal_core::proxy::refused;
use shoal_protocol::executions::ServiceLimit;
use shoal_protocol::hub::upstream_limits::{LiftedBy, ReportedLift};
use shoal_proxy::{Probed, StoredRequest};

use super::accounts::Unknown;
use super::standing::{Met, Route};
use super::{UNNAMED_LIMIT_FOR, gone_executions};
use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use crate::time::UnixTime;

/// How often the daemon looks for a probe that is due.
const PASS_EVERY: Duration = Duration::from_secs(60);

pub mod choice;

use choice::Chosen;

/// Probe the standing limits as their probes come due.
pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    loop {
        let pass = {
            let _operation = agents.gates.operation().await;
            let pass = agents.probe_pass(&*daemon, UnixTime::now());
            agents.slow_record.pass("upstream probes", pass).await
        };
        // A key's command and a probe wait on what no daemon stop waits for.
        match pass {
            Ok(Pass { due, unknown }) => {
                agents.learn_proxy_accounts(&*daemon, unknown).await;
                for chosen in due {
                    tokio::time::sleep(agents.probe_delay()).await;
                    // Another machine of the hub may have probed meanwhile.
                    if agents.still_due(&chosen, UnixTime::now()) {
                        agents.probe(&*daemon, chosen).await;
                    }
                }
            }
            Err(error) => log!("upstream probes: {error:#}"),
        }
        tokio::time::sleep(PASS_EVERY).await;
    }
}

/// What a probe pass found to do once it leaves the gate.
struct Pass {
    /// The probes due.
    due: Vec<Chosen>,
    /// The keyed proxies of queued agents whose accounts to learn.
    unknown: Vec<Unknown>,
}

impl Agents {
    /// The probes due at `now`, once the requests kept for limits that
    /// lifted or executions that are gone are forgotten, and the keyed
    /// proxies of the queued agents whose accounts are unknown.
    async fn probe_pass(&self, daemon: &dyn Daemon, now: UnixTime) -> Result<Pass> {
        self.forget_lapsed_upstream_limits(now).await;
        self.forget_gone_refused_requests().await?;
        let (chosen, unknown) = self.choose_probes(daemon, now).await?;
        let limits = self.upstream_limits.lock().unwrap();
        let due = choice::due(&limits, chosen, now);
        Ok(Pass { due, unknown })
    }

    /// The wait before a due probe goes: a random spread while another
    /// machine of the hub may probe the same key, and none otherwise.
    fn probe_delay(&self) -> Duration {
        let alone = self.shared_limits.elsewhere().borrow().is_empty();
        match alone {
            true => Duration::ZERO,
            false => super::probes::probe_delay(crate::turn_retry::spread()),
        }
    }

    /// Whether the probe `chosen` is still due at `now`.
    fn still_due(&self, chosen: &Chosen, now: UnixTime) -> bool {
        let limits = self.upstream_limits.lock().unwrap();
        !choice::due(&limits, vec![chosen.clone()], now).is_empty()
    }

    /// Forget the requests kept for the limits that no longer stand at
    /// `now`, which their named end lifted.
    async fn forget_lapsed_upstream_limits(&self, now: UnixTime) {
        let lapsed = self.change_upstream_limits(now, |limits| limits.forget_lapsed(now));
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
        let gone = gone_executions(&self.store.state(), kept);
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
    /// key, which the limits note as the key's probe request; and the
    /// queued agents' keyed proxies whose accounts are unknown.
    async fn choose_probes(
        &self,
        daemon: &dyn Daemon,
        now: UnixTime,
    ) -> Result<(Vec<Chosen>, Vec<Unknown>)> {
        let (candidates, unknown) = match self.upstream_limit_stands(now) {
            true => {
                let senders = self.ranked_senders(daemon).await?;
                let limits = self.upstream_limits.lock().unwrap();
                let held = choice::held_restores(&limits, &senders, now);
                (held, super::accounts::unknown(&limits, &senders))
            }
            false => (Vec::new(), Vec::new()),
        };
        let dir = self.paths.refused_requests();
        let chosen = tokio::task::spawn_blocking(move || {
            choice::first_kept(candidates, |execution, key| {
                refused::kept(&dir, execution, key)
            })
        });
        let chosen = chosen.await?;
        let requests = (chosen.iter())
            .map(|chosen| (chosen.key.clone(), chosen.execution.clone()))
            .collect();
        (self.upstream_limits.lock().unwrap()).choose_probe_requests(requests);
        Ok((chosen, unknown))
    }

    /// Send the request `chosen` names to its key's upstream, and act on
    /// what the upstream did with it.
    async fn probe(&self, daemon: &dyn crate::daemon::Daemon, chosen: Chosen) {
        let now = UnixTime::now();
        // A probe that cannot go counts too, so it waits for the next one.
        self.change_upstream_limits(now, |limits| limits.probed(&chosen.key, now));
        match self.send_probe(&chosen).await {
            Ok(probed) => self.probed(daemon, &chosen, probed, now).await,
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
    async fn probed(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        chosen: &Chosen,
        probed: Probed,
        now: UnixTime,
    ) {
        match probed {
            Probed::Answered => {
                let why = format!("{} got an answer", Probe(chosen));
                let found = ReportedLift {
                    at: now,
                    by: LiftedBy::Probe,
                };
                self.lift_upstream_limit(daemon, &chosen.key, why, Some(found))
                    .await;
            }
            Probed::Limited {
                failure,
                wait,
                retry_after,
            } => {
                (self.keep_probed_limit(daemon, chosen, failure, wait, retry_after, now)).await;
            }
            Probed::Failed(failure) => log!("{} failed: {failure:?}", Probe(chosen)),
        }
    }

    /// Keep the limit standing that refused the probe `chosen` at `now`
    /// for `failure`, until `wait` when the upstream named when, holding
    /// the turn retries it holds, and note the wait its `Retry-After` asked
    /// for.
    async fn keep_probed_limit(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        chosen: &Chosen,
        failure: shoal_proxy::Failure,
        wait: Option<Duration>,
        retry_after: Option<Duration>,
        now: UnixTime,
    ) {
        let met = self.refusal(chosen, failure, wait, now);
        self.change_upstream_limits(now, |limits| {
            limits.refused(&chosen.key, now, retry_after.map(|wait| now + wait));
            limits.keep(&chosen.execution, None, chosen.key.clone(), met, now);
        });
        let until = met.until.local_seconds();
        log!("{} refused until {until}", Probe(chosen));
        (self.hold_limited_retries(daemon, &chosen.execution, &chosen.key, met.until)).await;
        self.follow_up(daemon, crate::follow_ups::FollowUps::wake_queue())
            .await;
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
        let api = (limits.standing(now).get(&chosen.key)).and_then(|standing| standing.met.api);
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
