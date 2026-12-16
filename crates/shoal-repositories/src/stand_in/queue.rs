//! An agent queue that admits every seed build at once, keeping its runs,
//! until a test holds its repository's builds or stops it.
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_curves::Cpu;
use shoal_daemon_base::run_usage::RunUsage;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::scope_tokens::ScopeToken;

use super::Recorded;
use crate::daemon::{Queue, SeedAdmission, SeedJobs};

/// The seed builds the agent queue admitted: whether protection stops the
/// running one, the repositories whose builds wait to be let go, the builds
/// that asked for an admission, the process groups they said they ran in,
/// and the runs they reported.
#[derive(Clone)]
pub(crate) struct SeedBuilds {
    pub(crate) stop: Arc<tokio::sync::watch::Sender<bool>>,
    pub(crate) held: Arc<tokio::sync::watch::Sender<HashSet<RepositoryId>>>,
    pub(crate) asked: Arc<tokio::sync::watch::Sender<usize>>,
    pub(crate) groups: Arc<Mutex<Vec<Option<u32>>>>,
    pub(crate) runs: Arc<Mutex<Vec<RunUsage>>>,
    pub(crate) scope_token: ScopeToken,
    /// None where the daemon leaves builds' jobs to their tools.
    pub(crate) jobserver_grants: Arc<Mutex<Option<tokio::sync::watch::Sender<u32>>>>,
    pub(crate) jobserver_holds: Arc<Mutex<Vec<shoal_protocol::runs::Tokens>>>,
    /// How many jobs each build that asked for an admission runs at once.
    pub(crate) jobs: Arc<Mutex<Vec<SeedJobs>>>,
}

impl Default for SeedBuilds {
    fn default() -> Self {
        Self {
            stop: Arc::new(tokio::sync::watch::channel(false).0),
            held: Arc::new(tokio::sync::watch::channel(HashSet::new()).0),
            asked: Arc::new(tokio::sync::watch::channel(0).0),
            groups: Default::default(),
            runs: Default::default(),
            scope_token: ScopeToken::generate(),
            jobserver_grants: Default::default(),
            jobserver_holds: Default::default(),
            jobs: Default::default(),
        }
    }
}

impl SeedBuilds {
    /// Keep the builds of `repository` waiting for their admission until
    /// [`Self::release`].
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

    /// The admission of a build of the seed of `repository`.
    pub(crate) fn admission(&self, repository: &RepositoryId) -> Admission {
        Admission {
            builds: self.clone(),
            repository: repository.clone(),
        }
    }

    /// Wait until `count` builds have asked for an admission.
    pub(crate) async fn asked_for(&self, count: usize) {
        let mut asked = self.asked.subscribe();
        asked.wait_for(|asked| *asked >= count).await.unwrap();
    }
}

/// One build's admission, which waits while its repository is held.
pub(crate) struct Admission {
    builds: SeedBuilds,
    repository: RepositoryId,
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
        repository: &'a RepositoryId,
        jobs: SeedJobs,
        _: bool,
    ) -> BoxFuture<'a, Result<Box<dyn SeedAdmission + 'a>>> {
        self.seed_builds.jobs.lock().unwrap().push(jobs);
        let admission: Box<dyn SeedAdmission> = Box::new(self.seed_builds.admission(repository));
        self.seed_builds.asked.send_modify(|asked| *asked += 1);
        Box::pin(async { Ok(admission) })
    }

    fn seed_waits_changed(&self) {}
}
