//! An agent queue that admits every seed build at once, keeping its runs,
//! until a test stops it.
use std::sync::{Arc, Mutex};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::run_usage::RunUsage;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::scope_tokens::ScopeToken;

use super::Recorded;
use crate::daemon::{Queue, SeedAdmission};

/// The seed builds the agent queue admitted: whether protection stops the
/// running one, the process groups they said they ran in, and the runs they
/// reported.
#[derive(Clone)]
pub(crate) struct SeedBuilds {
    pub(crate) stop: Arc<tokio::sync::watch::Sender<bool>>,
    pub(crate) groups: Arc<Mutex<Vec<Option<u32>>>>,
    pub(crate) runs: Arc<Mutex<Vec<RunUsage>>>,
    pub(crate) scope_token: ScopeToken,
}

impl Default for SeedBuilds {
    fn default() -> Self {
        Self {
            stop: Arc::new(tokio::sync::watch::channel(false).0),
            groups: Default::default(),
            runs: Default::default(),
            scope_token: ScopeToken::generate(),
        }
    }
}

impl SeedAdmission for SeedBuilds {
    fn admitted(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }

    fn stopped(&self) -> tokio::sync::watch::Receiver<bool> {
        self.stop.subscribe()
    }

    fn using(&self, _: u64) {}

    fn runs_in(&self, group: Option<u32>) {
        self.groups.lock().unwrap().push(group);
    }

    fn ran(&self, run: RunUsage) -> BoxFuture<'_, ()> {
        self.runs.lock().unwrap().push(run);
        Box::pin(async {})
    }

    fn scope_token(&self) -> &ScopeToken {
        &self.scope_token
    }
}

impl Queue for Recorded {
    fn admit_seed_build<'a>(
        &'a self,
        _: &'a RepositoryId,
        _: bool,
    ) -> BoxFuture<'a, Result<Box<dyn SeedAdmission + 'a>>> {
        let admission: Box<dyn SeedAdmission> = Box::new(self.seed_builds.clone());
        Box::pin(async { Ok(admission) })
    }
}
