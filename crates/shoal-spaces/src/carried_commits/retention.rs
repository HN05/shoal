use crate::Spaces;
use crate::daemon::Daemon;
use shoal_store::State;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_refs::CommitId;

/// Covers a launch that never came, as when the other machine lost its link
/// before it forwarded the launch.
const UNCLAIMED: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
pub struct CarriedHolds {
    held: std::sync::Mutex<Vec<Hold>>,
    /// Held while a hold is taken, and while a release reads what needs carried
    /// refs and deletes the rest, so it never deletes one a hold taken
    /// meanwhile keeps.
    releasing: tokio::sync::Mutex<()>,
    swept: AtomicBool,
    failed: std::sync::Mutex<Vec<RepositoryId>>,
}

struct Hold {
    origin: String,
    repository: RepositoryId,
    commit: CommitId,
    since: Instant,
}

impl Hold {
    fn lapsed(&self) -> bool {
        self.since.elapsed() >= UNCLAIMED
    }
}

pub type Carried<'a> = (&'a str, &'a CommitId);

impl CarriedHolds {
    pub async fn take(&self, repository: &RepositoryId, (origin, commit): Carried<'_>) {
        let _releasing = self.releasing.lock().await;
        self.held.lock().unwrap().push(Hold {
            origin: origin.to_owned(),
            repository: repository.clone(),
            commit: commit.clone(),
            since: Instant::now(),
        });
    }

    fn give_up(&self, (origin, commit): Carried<'_>) -> Option<RepositoryId> {
        let mut held = self.held.lock().unwrap();
        let position =
            (held.iter()).position(|hold| hold.origin == origin && hold.commit == *commit)?;
        Some(held.remove(position).repository)
    }

    fn kept(&self, repository: &RepositoryId) -> Vec<CommitId> {
        let held = self.held.lock().unwrap();
        (held.iter())
            .filter(|hold| hold.repository == *repository && !hold.lapsed())
            .map(|hold| hold.commit.clone())
            .collect()
    }

    fn retry(&self, repository: &RepositoryId) {
        let mut failed = self.failed.lock().unwrap();
        if !failed.contains(repository) {
            failed.push(repository.clone());
        }
    }

    fn take_failed(&self) -> Vec<RepositoryId> {
        std::mem::take(&mut *self.failed.lock().unwrap())
    }

    fn give_up_lapsed(&self) -> Vec<RepositoryId> {
        let mut held = self.held.lock().unwrap();
        let (lapsed, kept) = std::mem::take(&mut *held)
            .into_iter()
            .partition(Hold::lapsed);
        *held = kept;
        lapsed
            .into_iter()
            .map(|hold: Hold| hold.repository)
            .collect()
    }
}

struct Needs {
    held: Vec<CommitId>,
    pending: Vec<String>,
    bases: Vec<CommitId>,
    /// A replica's inspection compares its files with its snapshot.
    snapshots: Vec<CommitId>,
}

impl Needs {
    /// A recorded base needs the ref only while no branch holds it.
    async fn need(&self, path: &std::path::Path, commit: &CommitId) -> Result<bool> {
        if self.held.contains(commit)
            || self.snapshots.contains(commit)
            || self.pending.iter().any(|rev| *commit == **rev)
        {
            return Ok(true);
        }
        if !self.bases.contains(commit) {
            return Ok(false);
        }
        Ok(!crate::git::clone_base::held_by_branch(path, commit).await?)
    }
}

impl Spaces {
    pub async fn release_carried_hold(&self, daemon: &dyn Daemon, carried: Carried<'_>) {
        if let Some(repository) = self.carried_holds.give_up(carried) {
            self.release_carried(daemon, &repository).await;
        }
    }

    /// A restart leaves every repository's carried refs without the holds that
    /// kept them, so the first pass since the daemon started releases them all.
    pub async fn release_unclaimed_carried(&self, daemon: &dyn Daemon) -> Result<()> {
        let mut repositories = match self.carried_holds.swept.swap(true, Ordering::Relaxed) {
            true => self.carried_holds.give_up_lapsed(),
            false => (daemon.repositories().all().await?.into_iter())
                .map(|repository| repository.id)
                .collect(),
        };
        for failed in self.carried_holds.take_failed() {
            if !repositories.contains(&failed) {
                repositories.push(failed);
            }
        }
        for repository in repositories {
            self.release_carried(daemon, &repository).await;
        }
        Ok(())
    }

    pub async fn release_carried(&self, daemon: &dyn Daemon, repository: &RepositoryId) {
        if let Err(error) = self.release_unneeded(daemon, repository).await {
            crate::log!("carried commits of repository {repository} kept: {error:#}");
            self.carried_holds.retry(repository);
        }
    }

    async fn release_unneeded(&self, daemon: &dyn Daemon, id: &RepositoryId) -> Result<()> {
        let _releasing = self.carried_holds.releasing.lock().await;
        let repositories = daemon.repositories().all().await?;
        let Some(repository) = repositories.iter().find(|repository| repository.id == *id) else {
            return Ok(());
        };
        let path = &repository.path;
        let carried = crate::git::clone_base::carried(path).await?;
        if carried.is_empty() {
            return Ok(());
        }
        let needs = self.carried_needs(id).await?;
        for commit in carried {
            if !needs.need(path, &commit).await? {
                crate::git::clone_base::drop_carried(path, &commit).await?;
            }
        }
        Ok(())
    }

    async fn carried_needs(&self, id: &RepositoryId) -> Result<Needs> {
        let held = self.carried_holds.kept(id);
        let state = self.store.state();
        let pending = crate::workspace::pending_revisions(&state, id)?;
        let bases = recorded_bases(&state, id);
        let snapshots = crate::replicas::records::snapshots_in(&state, id);
        Ok(Needs {
            held,
            pending,
            bases,
            snapshots,
        })
    }
}

fn recorded_bases(state: &State, repository: &RepositoryId) -> Vec<CommitId> {
    (shoal_store::spaces::workspace_rows_of(state, repository).into_iter())
        .filter_map(|workspace| Some(workspace.base()?.commit.clone()))
        .collect()
}

#[cfg(test)]
mod tests;
