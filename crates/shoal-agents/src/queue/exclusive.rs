use std::collections::HashSet;

use anyhow::{Result, bail};
use shoal_ids::{
    cache_claim_ids::CacheClaimId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
};
use shoal_protocol::rank::Dependency;
use shoal_schedule::exclusive::{Need, eligible};
use shoal_schedule::snapshot::CommandWait;
use shoal_store::State;

use super::AgentQueue;
use crate::{
    Agents, cache_claims,
    cache_claims::Request,
    model::{BusyCache, CacheHolder, HeldBy},
    process::identity,
};

/// The next pass looks again.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_millis(50);
const LOOKS: usize = 4;

type RepositoryCache = (RepositoryId, String);

pub(super) fn holds(
    state: &State,
    requests: &[(QueueEntryId, Request)],
) -> Vec<(QueueEntryId, HeldBy)> {
    let mut held = HashSet::new();
    for (_, request) in requests {
        let repository = &request.repository;
        let caches = cache_claims::held(state, repository);
        held.extend(caches.into_iter().map(|cache| (repository.clone(), cache)));
    }
    let waiting: Vec<Vec<Need<RepositoryCache>>> = (requests.iter())
        .map(|(_, request)| in_repository(request))
        .collect();
    (requests.iter().zip(eligible(&held, &waiting)))
        .filter_map(|((id, request), eligible)| {
            let busy = eligible.err()?.0.into_iter().map(|(_, cache)| cache);
            Some((id.clone(), busy_hold(state, &request.repository, busy)))
        })
        .collect()
}

fn in_repository(request: &Request) -> Vec<Need<RepositoryCache>> {
    (request.needs.iter())
        .map(|need| Need {
            cache: (request.repository.clone(), need.cache.clone()),
            when_busy: need.when_busy,
        })
        .collect()
}

fn busy_hold(
    state: &State,
    repository: &RepositoryId,
    caches: impl Iterator<Item = String>,
) -> HeldBy {
    let caches = caches.map(|cache| BusyCache {
        holder: cache_claims::holder(state, repository, &cache).unwrap_or(CacheHolder::WorkAhead),
        cache,
    });
    HeldBy::CachesBusy {
        caches: caches.collect(),
    }
}

impl Agents {
    /// One request claims at a time: a dispatcher's pass and a start by hand may
    /// both admit the same one, and the claim of one must not go as the other finds
    /// it started.
    pub(super) async fn admit_claiming(
        &self,
        id: &QueueEntryId,
        admit: fn(&AgentQueue, &QueueEntryId) -> Option<bool>,
    ) -> Result<Option<bool>> {
        let _claiming = self.agent_queue.claiming.lock().await;
        let mut given = false;
        if let Some(request) = self.agent_queue.claims_of(id) {
            let claimed = (self.store)
                .write(move |tx| Ok(cache_claims::claim(tx, &request)))
                .await?;
            let Some(claim) = claimed else {
                return Ok(Some(false));
            };
            given = self.agent_queue.give_claim(id, claim.id);
        }
        let admitted = admit(&self.agent_queue, id);
        if given && admitted == Some(false) {
            self.agent_queue.withdraw_claim(id);
        }
        Ok(admitted)
    }

    pub(super) async fn start_oneshot_now(&self, id: &QueueEntryId, name: &str) -> Result<()> {
        self.ensure_caches_free(id, name)?;
        match self.admit_claiming(id, AgentQueue::start_oneshot).await? {
            Some(true) => Ok(()),
            Some(false) | None => {
                self.ensure_caches_free(id, name)?;
                bail!("{name} is no longer waiting")
            }
        }
    }

    fn ensure_caches_free(&self, id: &QueueEntryId, name: &str) -> Result<()> {
        let Some(request) = self.agent_queue.claims_of(id) else {
            return Ok(());
        };
        let state = self.store.state();
        let held = cache_claims::held(&state, &request.repository);
        let mut busy = request.awaited();
        busy.retain(|cache| held.contains(cache));
        if busy.is_empty() {
            return Ok(());
        }
        let hold = busy_hold(&state, &request.repository, busy.into_iter());
        let held_by = shoal_protocol::queue::holds::held_by_label(&hold);
        bail!("{name} waits for {held_by}, which no start skips")
    }

    pub fn command_waits(&self) -> Vec<CommandWait> {
        let state = self.store.state();
        let mut waits = self.agent_queue.command_waits();
        let holders = self.agent_queue.claiming_commands();
        for (waiter, request) in self.agent_queue.claiming_waiters() {
            let holding =
                cache_claims::holding_any(&state, &request.repository, &request.awaited());
            waits.extend(holding.iter().filter_map(|claim| {
                Some(CommandWait {
                    waiter: waiter.clone(),
                    holder: holders.get(claim)?.clone(),
                    dependency: Dependency::Cache,
                })
            }));
        }
        waits
    }

    pub(super) async fn release_ended_claims(&self) -> Result<()> {
        let mut ended = self.agent_queue.take_ended_claims();
        if ended.is_empty() {
            return Ok(());
        }
        let writing = self.stop_ended_steps(&ended).await;
        ended.retain(|claim| !writing.contains(claim));
        self.agent_queue.keep_ended_claims(writing);
        let releasing = ended.clone();
        let released = self.store.write(move |tx| {
            for claim in &releasing {
                cache_claims::end(tx, claim);
            }
            Ok(())
        });
        released.await.inspect_err(|_| {
            self.agent_queue.keep_ended_claims(ended);
        })
    }

    /// Returns the claims of those not proven gone.
    async fn stop_ended_steps(&self, claims: &[CacheClaimId]) -> HashSet<CacheClaimId> {
        let warmings = cache_claims::warmings_among(&self.store.state(), claims);
        if warmings.is_empty() {
            return warmings;
        }
        for _ in 0..LOOKS {
            match self.kill_steps(&warmings).await {
                Ok(true) => return HashSet::new(),
                Ok(false) => tokio::time::sleep(LOOK_AGAIN).await,
                Err(error) => {
                    crate::log!("an ended warming keeps its exclusive caches: {error:#}");
                    break;
                }
            }
        }
        warmings
    }

    async fn kill_steps(&self, claims: &HashSet<CacheClaimId>) -> Result<bool> {
        let left = self.inventories.scan_cache_claims(claims.clone()).await?;
        identity::kill_verified(&left)?;
        Ok(left.is_empty())
    }

    /// Runs before this daemon admits any work.
    pub async fn take_over_cache_claims(&self) -> Result<()> {
        (self.store)
            .write(|tx| {
                cache_claims::take_over(tx);
                Ok(())
            })
            .await
    }

    pub fn left_warmings(&self, repository: &RepositoryId) -> Vec<String> {
        let left = cache_claims::left_warmings(&self.store.state(), repository);
        left.into_values().collect()
    }

    /// Call once their containers are gone.
    pub fn end_left_warmings(&self, repository: &RepositoryId, cache: &str) {
        let left = cache_claims::left_warmings(&self.store.state(), repository);
        let of_cache = (left.into_iter()).filter(|(_, warmed)| warmed == cache);
        self.agent_queue
            .end_claims(of_cache.map(|(claim, _)| claim));
    }

    pub fn cache_claims_in(&self, repository: &RepositoryId) -> HashSet<CacheClaimId> {
        cache_claims::claims_in(&self.store.state(), repository)
    }
}

#[cfg(test)]
mod tests;
