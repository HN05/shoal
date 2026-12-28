use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_curves::Cpu;
use shoal_daemon_base::run_usage::RunUsage;
use shoal_ids::{cache_claim_ids::CacheClaimId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_schedule::warmth::Demand;

use super::Recorded;
use crate::daemon::{Queue, SeedAdmission, SeedJobs, SeedRequest};

/// A cache with what its warming demands of others.
type CacheDemands = (String, Vec<Demand>);

#[derive(Clone)]
pub(crate) struct SeedBuilds {
    pub(crate) stop: Arc<tokio::sync::watch::Sender<bool>>,
    pub(crate) held: Arc<tokio::sync::watch::Sender<HashSet<RepositoryId>>>,
    pub(crate) released: Arc<tokio::sync::Notify>,
    pub(crate) asked: Arc<tokio::sync::watch::Sender<usize>>,
    pub(crate) groups: Arc<Mutex<Vec<Option<u32>>>>,
    pub(crate) runs: Arc<Mutex<Vec<RunUsage>>>,
    pub(crate) scope_token: ScopeToken,
    pub(crate) jobserver_grants: Arc<Mutex<Option<tokio::sync::watch::Sender<u32>>>>,
    pub(crate) jobserver_holds: Arc<Mutex<Vec<shoal_protocol::runs::Tokens>>>,
    pub(crate) jobs: Arc<Mutex<Vec<SeedJobs>>>,
    /// What each build asked for demanded of other caches.
    pub(crate) demands: Arc<Mutex<Vec<CacheDemands>>>,
    /// The exclusive caches each build asked for claims.
    pub(crate) exclusive: Arc<Mutex<Vec<Vec<String>>>>,
    /// What the builds admitted next hold their caches by.
    pub(crate) cache_claim: Arc<Mutex<Option<CacheClaimId>>>,
}

impl Default for SeedBuilds {
    fn default() -> Self {
        Self {
            stop: Arc::new(tokio::sync::watch::channel(false).0),
            held: Arc::new(tokio::sync::watch::channel(HashSet::new()).0),
            released: Default::default(),
            asked: Arc::new(tokio::sync::watch::channel(0).0),
            groups: Default::default(),
            runs: Default::default(),
            scope_token: ScopeToken::generate(),
            jobserver_grants: Default::default(),
            jobserver_holds: Default::default(),
            jobs: Default::default(),
            demands: Default::default(),
            exclusive: Default::default(),
            cache_claim: Default::default(),
        }
    }
}

impl SeedBuilds {
    pub(crate) fn hold(&self, repository: &RepositoryId) {
        self.held.send_modify(|held| {
            held.insert(repository.clone());
        });
    }

    pub(crate) fn release(&self, repository: &RepositoryId) {
        self.held.send_modify(|held| {
            held.remove(repository);
        });
    }

    pub(crate) fn admission(&self, repository: &RepositoryId) -> Admission {
        Admission {
            builds: self.clone(),
            repository: repository.clone(),
        }
    }

    pub(crate) async fn asked_for(&self, count: usize) {
        let mut asked = self.asked.subscribe();
        asked.wait_for(|asked| *asked >= count).await.unwrap();
    }
}

pub(crate) struct Admission {
    builds: SeedBuilds,
    repository: RepositoryId,
}

impl Drop for Admission {
    fn drop(&mut self) {
        self.builds.released.notify_one();
    }
}

impl SeedAdmission for Admission {
    fn admitted(&mut self) -> BoxFuture<'_, ()> {
        let mut held = self.builds.held.subscribe();
        Box::pin(async move {
            let free = held.wait_for(|held| !held.contains(&self.repository));
            free.await.unwrap();
        })
    }

    fn stopped(&self) -> tokio::sync::watch::Receiver<bool> {
        self.builds.stop.subscribe()
    }

    fn using(&self, _: u64, _: u64, _: u64) {}

    fn reads(&self, _: u64, _: Option<Cpu>, _: Option<u32>) {}

    fn runs_in(&self, group: Option<u32>) {
        self.builds.groups.lock().unwrap().push(group);
    }

    fn ran(&self, run: RunUsage) -> BoxFuture<'_, ()> {
        self.builds.runs.lock().unwrap().push(run);
        Box::pin(async {})
    }

    fn scope_token(&self) -> &ScopeToken {
        &self.builds.scope_token
    }

    fn cache_claim(&self) -> Option<CacheClaimId> {
        self.builds.cache_claim.lock().unwrap().clone()
    }

    fn jobserver_grants(&self) -> Option<tokio::sync::watch::Receiver<u32>> {
        let grants = self.builds.jobserver_grants.lock().unwrap();
        grants.as_ref().map(|grants| grants.subscribe())
    }

    fn jobserver_holds(&self, tokens: shoal_protocol::runs::Tokens) {
        self.builds.jobserver_holds.lock().unwrap().push(tokens);
    }
}

impl Queue for Recorded {
    fn admit_seed_build<'a>(
        &'a self,
        request: SeedRequest<'a>,
    ) -> BoxFuture<'a, Result<Box<dyn SeedAdmission + 'a>>> {
        let builds = &self.seed_builds;
        builds.jobs.lock().unwrap().push(request.jobs);
        let demanded = (request.cache.to_owned(), request.demands);
        builds.demands.lock().unwrap().push(demanded);
        builds.exclusive.lock().unwrap().push(request.exclusive);
        let admission: Box<dyn SeedAdmission> = Box::new(builds.admission(request.repository));
        self.seed_builds.asked.send_modify(|asked| *asked += 1);
        Box::pin(async { Ok(admission) })
    }

    fn left_warmings(&self, _: &RepositoryId) -> Vec<String> {
        self.left_warmings.lock().unwrap().clone()
    }

    fn end_left_warmings(&self, _: &RepositoryId, cache: &str) {
        let mut earlier = self.left_warmings.lock().unwrap();
        earlier.retain(|warming| warming != cache);
    }

    fn cache_claims(&self, _: &RepositoryId) -> std::collections::HashSet<CacheClaimId> {
        self.cache_claims.lock().unwrap().clone()
    }

    fn seed_waits_changed(&self) {}

    fn asked_at_once(&self, space: &SpaceId) -> bool {
        self.asked_at_once.lock().unwrap().contains(space)
    }
}
