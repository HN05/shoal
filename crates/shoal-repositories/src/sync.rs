//! Keeps each registered checkout's default branch in sync with its remote,
//! as `docs/design/git.md` describes. `shoal repo sync` and decisions that
//! need the remote's state now sync through the same path.
use shoal_ids::repository_ids::RepositoryId;
use shoal_refs::BranchName;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use anyhow::{Error, Result};
use tokio::{
    sync::Notify,
    task::{self, JoinError, JoinSet},
    time::{Instant, sleep_until},
};

use self::health::Health;
use shoal_core::repository::Selector;
use shoal_daemon_base::{
    alerts::NewAlert,
    log,
    notifications::{About, AlertKind},
};
use shoal_protocol::{
    model::{CheckoutSync, SyncedRepository},
    time::UnixTime,
};

use crate::{Repositories, daemon::Daemon};

mod health;
mod superseded;
#[cfg(test)]
mod tests;

const SYNC_INTERVAL: Duration = Duration::from_secs(60);
/// A fetch at most this old still shows what the remote's default branch
/// has, for decisions that would otherwise fetch it themselves.
const FRESH_FOR: Duration = Duration::from_secs(10 * 60);

/// What the syncs of each repository found, and the repositories to sync
/// before the next scheduled pass.
#[derive(Default)]
pub(crate) struct Syncs {
    repositories: Mutex<HashMap<RepositoryId, Health>>,
    requested: Mutex<HashSet<RepositoryId>>,
    wake: Notify,
}

impl Syncs {
    fn lock(&self) -> MutexGuard<'_, HashMap<RepositoryId, Health>> {
        self.repositories
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn fetched(&self, repository_id: &RepositoryId, at: Instant) {
        self.lock()
            .entry(repository_id.clone())
            .or_default()
            .fetched(at);
    }

    fn fetched_since(&self, repository_id: &RepositoryId, since: Instant) -> bool {
        self.lock()
            .get(repository_id)
            .is_some_and(|health| health.fetched_since(since))
    }

    fn record(&self, repository_id: &RepositoryId, error: Option<&Error>) {
        self.lock()
            .entry(repository_id.clone())
            .or_default()
            .record(error, Instant::now(), UnixTime::now());
    }

    /// Forget the repositories no longer registered.
    fn retain(&self, repository_ids: &[RepositoryId]) {
        self.lock().retain(|id, _| repository_ids.contains(id));
    }

    /// The failures to tell the user about, each once.
    fn unnotified(&self) -> Vec<(RepositoryId, String)> {
        let now = Instant::now();
        self.lock()
            .iter_mut()
            .filter_map(|(id, health)| Some((id.clone(), health.notify(now)?)))
            .collect()
    }

    /// Sync `repository_id` before the next scheduled pass.
    fn request(&self, repository_id: &RepositoryId) {
        self.requested
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(repository_id.clone());
        self.wake.notify_one();
    }

    fn take_requested(&self) -> Vec<RepositoryId> {
        self.requested
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain()
            .collect()
    }
}

enum Fetch {
    Immediate,
    Background,
}

/// How far a sync got.
enum Synced {
    /// The remotes could not be fetched.
    Unfetched(Error),
    /// The remotes were fetched; the local default branch followed them or
    /// could not.
    Fetched(Result<SyncedRepository>),
}

impl Synced {
    fn error(&self) -> Option<&Error> {
        match self {
            Synced::Unfetched(error) | Synced::Fetched(Err(error)) => Some(error),
            Synced::Fetched(Ok(_)) => None,
        }
    }
}

impl Repositories {
    /// Fetch the repository's default branch and fast-forward the local one,
    /// as the background syncs do.
    pub async fn sync_repository(
        &self,
        daemon: &dyn Daemon,
        selector: &Selector,
    ) -> Result<SyncedRepository> {
        let repo = self.repository(selector).await?;
        match self.sync(daemon, &repo.id, Fetch::Immediate).await {
            Synced::Unfetched(error) => Err(error),
            Synced::Fetched(synced) => synced,
        }
    }

    /// Fetch the default branch's remotes now, for a decision that needs what
    /// they have; a local default branch that cannot follow them does not
    /// fail it.
    pub async fn fetch_default_branch(
        &self,
        daemon: &dyn Daemon,
        repository_id: &RepositoryId,
    ) -> Result<()> {
        match self.sync(daemon, repository_id, Fetch::Immediate).await {
            Synced::Unfetched(error) => Err(error),
            Synced::Fetched(_) => Ok(()),
        }
    }

    /// Whether the default branch's remotes were fetched recently, fetching
    /// them unless they were. Stale refs may show changes the default branch
    /// no longer has, so after a failed fetch nothing that depends on it is
    /// decided.
    pub async fn default_branch_fresh(
        &self,
        daemon: &dyn Daemon,
        repository_id: &RepositoryId,
    ) -> bool {
        let since = Instant::now().checked_sub(FRESH_FOR);
        if since.is_some_and(|since| self.syncs.fetched_since(repository_id, since)) {
            return true;
        }
        match self.fetch_default_branch(daemon, repository_id).await {
            Ok(()) => true,
            Err(error) => {
                log!("could not fetch the default branch: {error:#}");
                false
            }
        }
    }

    /// How the background sync of the repository went, once it was tried.
    pub fn checkout_sync(&self, repository_id: &RepositoryId) -> Option<CheckoutSync> {
        self.syncs
            .lock()
            .get(repository_id)
            .and_then(|health| health.view(repository_id))
    }

    /// The registered repositories whose syncs have failed long enough to
    /// need the user.
    pub async fn failing_syncs(&self) -> Result<Vec<CheckoutSync>> {
        let repositories = self.list();
        let now = Instant::now();
        let syncs = self.syncs.lock();
        Ok(repositories
            .iter()
            .filter_map(|repo| {
                let health = syncs.get(&repo.id)?;
                health.needs_user(now).then(|| health.view(&repo.id))?
            })
            .collect())
    }

    /// Sync `repository_id` before the next scheduled pass.
    pub fn request_sync(&self, repository_id: &RepositoryId) {
        self.syncs.request(repository_id);
    }

    /// One sync, recorded for status and later decisions.
    async fn sync(
        &self,
        daemon: &dyn Daemon,
        repository_id: &RepositoryId,
        fetch: Fetch,
    ) -> Synced {
        let synced = self
            .fetch_and_fast_forward(daemon, repository_id, fetch)
            .await;
        self.syncs.record(repository_id, synced.error());
        synced
    }

    /// Fetch under the repository's fetch gate, then fast-forward under its
    /// Git gate, so commands that take only the Git gate never wait on the
    /// remote.
    async fn fetch_and_fast_forward(
        &self,
        daemon: &dyn Daemon,
        repository_id: &RepositoryId,
        fetch: Fetch,
    ) -> Synced {
        let started = Instant::now();
        let fetched = {
            let _fetch = match fetch {
                Fetch::Immediate => self.gates.lock_fetch(repository_id).await,
                Fetch::Background => self.gates.lock_background_fetch(repository_id).await,
            };
            self.fetch_repository(daemon, repository_id).await
        };
        let default = match fetched {
            Ok(default) => default,
            Err(error) => return Synced::Unfetched(error),
        };
        self.syncs.fetched(repository_id, started);
        let _git = self.gates.lock_git(repository_id).await;
        let synced = async {
            // A move may have finished while the fetch ran.
            let repo = self.repository(repository_id).await?;
            daemon
                .branches()
                .fast_forward_default(&repo, &default)
                .await
        };
        Synced::Fetched(synced.await)
    }

    /// Fetch the repository's default-branch remotes; returns the default branch.
    async fn fetch_repository(
        &self,
        daemon: &dyn Daemon,
        repository_id: &RepositoryId,
    ) -> Result<BranchName> {
        let repo = self.repository(repository_id).await?;
        daemon.branches().fetch_default_remotes(&repo).await
    }

    /// Every registered repository, forgetting the syncs of those removed.
    fn registered_repository_ids(&self) -> Vec<RepositoryId> {
        let ids: Vec<RepositoryId> = self.list().into_iter().map(|repo| repo.id).collect();
        self.syncs.retain(&ids);
        ids
    }

    /// A scheduled or requested sync: logged when it fails, and told to the
    /// user once it has failed long enough. One that succeeds cancels the
    /// CI its default branch's tip superseded.
    async fn sync_in_background(&self, daemon: &dyn Daemon, repository_id: &RepositoryId) {
        let _operation = self.gates.background_pass().await;
        let synced = async {
            match self.sync(daemon, repository_id, Fetch::Background).await {
                Synced::Fetched(Ok(synced)) => self.cancel_superseded_runs(&synced).await,
                failed => {
                    if let Some(error) = failed.error() {
                        log!("sync of repository {repository_id}: {error:#}");
                    }
                }
            }
            self.notify_failing_syncs(daemon).await;
        };
        self.slow_record.pass("checkout sync", synced).await;
    }

    /// Tell the user about each sync that has failed long enough, once.
    pub(crate) async fn notify_failing_syncs(&self, daemon: &dyn Daemon) {
        for (repository_id, error) in self.syncs.unnotified() {
            let (Some(sync), Ok(repo)) = (
                self.checkout_sync(&repository_id),
                self.repository(&repository_id).await,
            ) else {
                continue;
            };
            let name = repo.name.unwrap_or_else(|| repo.path.display().to_string());
            let message = failure_message(&name, sync.failing_since, &error);
            let alert = NewAlert::shoal(AlertKind::SyncFailed, About::named(None), message);
            self.notifications
                .notify(daemon.coordinators(), alert)
                .await;
        }
    }
}

/// The notification for a repository whose syncs keep failing.
fn failure_message(name: &str, failing_since: Option<UnixTime>, error: &str) -> String {
    let since = failing_since.map_or_else(String::new, |since| {
        format!(" since {}", since.local_minutes())
    });
    format!(
        "the default branch of {name} has not synced{since}: {error}; retry with shoal repo sync"
    )
}

/// Sync every repository at once and then each [`SYNC_INTERVAL`], and a
/// requested one as soon as it is asked for.
pub async fn run(repositories: Arc<Repositories>, daemon: Arc<dyn Daemon>) {
    let mut next = Instant::now();
    let mut syncing = Syncing::default();
    loop {
        let due = if Instant::now() >= next {
            next = Instant::now() + SYNC_INTERVAL;
            repositories.syncs.take_requested();
            repositories.registered_repository_ids()
        } else {
            repositories.syncs.take_requested()
        };
        syncing.start(&repositories, &daemon, due);
        tokio::select! {
            _ = sleep_until(next) => {}
            _ = repositories.syncs.wake.notified() => {}
            Some(finished) = syncing.tasks.join_next_with_id(), if !syncing.tasks.is_empty() => {
                syncing.finished(&repositories, &daemon, finished);
            }
        }
    }
}

/// The repositories syncing now, each in a task of its own so one whose fetch
/// hangs or whose Git gate is held delays no other, and those due again
/// while they sync, which sync once more when they finish.
#[derive(Default)]
struct Syncing {
    tasks: JoinSet<()>,
    running: HashMap<task::Id, RepositoryId>,
    again: HashSet<RepositoryId>,
}

impl Syncing {
    fn start(
        &mut self,
        repositories: &Arc<Repositories>,
        daemon: &Arc<dyn Daemon>,
        repository_ids: Vec<RepositoryId>,
    ) {
        for repository_id in repository_ids {
            if self
                .running
                .values()
                .any(|running| running == &repository_id)
            {
                self.again.insert(repository_id);
                continue;
            }
            let (repositories, daemon) = (repositories.clone(), daemon.clone());
            let id = repository_id.clone();
            let handle = self
                .tasks
                .spawn(async move { repositories.sync_in_background(&*daemon, &id).await });
            self.running.insert(handle.id(), repository_id);
        }
    }

    fn finished(
        &mut self,
        repositories: &Arc<Repositories>,
        daemon: &Arc<dyn Daemon>,
        finished: Result<(task::Id, ()), JoinError>,
    ) {
        let id = match finished {
            Ok((id, ())) => id,
            Err(error) => {
                log!("checkout sync task failed: {error}");
                error.id()
            }
        };
        let Some(repository_id) = self.running.remove(&id) else {
            return;
        };
        if self.again.remove(&repository_id) {
            self.start(repositories, daemon, vec![repository_id]);
        }
    }
}
