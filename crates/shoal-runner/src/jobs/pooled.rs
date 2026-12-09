//! The CI jobs this machine claims from the hub's pool: the runner queues
//! each in the space the pool kept for it, says where it stands, and takes
//! it out again when the machine gives it back, as
//! `docs/design/runner.md#the-hub-pools-the-jobs` says.
use anyhow::{Context as _, Result};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    hub::pool::PooledTask,
    model::{QueuedJob, Repository},
    state::QueueState,
};

use super::{host_labels, reports::labels_as_matched};
use crate::{Runner, daemon::Daemon};

/// Where a job this machine claimed from the pool stands here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimedHere {
    /// Its entry waits in the queue, or its claim here has yet to launch
    /// its runner, which a failure to start passes the job over from.
    Waiting,
    /// Its entry waits in the queue while its repository's permit pool is
    /// full, which holds it back here.
    Held,
    /// Its runner launched, so it stays this machine's.
    Started,
    /// Neither its entry nor its claim is here.
    Gone,
}

impl Runner {
    /// Whether this machine's runner takes `job` of the repository of
    /// `origin` now: a job could start beside those in use, the runner runs
    /// it, as [`Self::runs_pooled_job`] says, and did not just find the
    /// repository's permit pool full, which holds its jobs back here.
    pub async fn takes_pooled_job(
        &self,
        daemon: &dyn Daemon,
        origin: &str,
        job: &QueuedJob,
    ) -> Result<bool> {
        if !daemon.queue().job_could_start().await? {
            return Ok(false);
        }
        let Some(repository) = repository_of(daemon, origin).await? else {
            return Ok(false);
        };
        if self.jobs.permits_busy(&repository.id) {
            return Ok(false);
        }
        self.runs_job_of(daemon, &repository, job).await
    }

    /// Whether this machine's runner runs `job` of the repository of
    /// `origin` at all, whatever room it has: it registers the repository,
    /// runs its jobs, has every label of the job and did not pass the job
    /// over.
    pub async fn runs_pooled_job(
        &self,
        daemon: &dyn Daemon,
        origin: &str,
        job: &QueuedJob,
    ) -> Result<bool> {
        let Some(repository) = repository_of(daemon, origin).await? else {
            return Ok(false);
        };
        self.runs_job_of(daemon, &repository, job).await
    }

    async fn runs_job_of(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        job: &QueuedJob,
    ) -> Result<bool> {
        let settings = daemon
            .settings()
            .repository_settings_from(&self.config(), &repository.id)
            .await?;
        if !settings.runner.enabled {
            return Ok(false);
        }
        let Some(registration) = self.runner_registration(&repository.id).await? else {
            return Ok(false);
        };
        // Compared as the forge matches them, as the reports keep them.
        let forge = self.forges.forge(&registration.forge_repository).await?;
        let labels = labels_as_matched(&forge, &host_labels(&settings.runner.labels));
        let wanted = labels_as_matched(&forge, &job.job.labels);
        if !wanted.iter().all(|label| labels.contains(label)) {
            return Ok(false);
        }
        let state = self.store.state();
        Ok(!super::queue::passed_over(
            &state,
            &repository.id,
            &job.job.handle,
        ))
    }

    /// The job of `task`, which waits in the hub's pool, as this machine
    /// queues it: its repository here, and the job linked to the spaces here
    /// its run is for.
    pub async fn pooled_job_here(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
    ) -> Result<(RepositoryId, QueuedJob)> {
        let mut job = task.job().context("the pooled task is a CI job")?.clone();
        let origin = (task.request.origin.as_deref())
            .context("a pooled job names its repository's origin")?;
        let repository = (repository_of(daemon, origin).await?)
            .context("this machine registers no repository of the job's origin")?;
        let present = daemon.spaces().present_spaces().await?;
        self.relink_job(&present, &repository.id, &mut job).await;
        Ok((repository.id, job))
    }

    /// Queue the job of `task`, which this machine claimed from the pool,
    /// in the task's space under its number, as [`Self::pooled_job_here`]
    /// links it, unless an earlier run here queued it. Returns its entry.
    pub async fn queue_claimed_job(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
    ) -> Result<QueueEntryId> {
        let (id, job) = self.pooled_job_here(daemon, task).await?;
        let records = self.records.clone();
        let (space, number) = (task.space.clone(), task.number);
        let name = task.name.clone();
        let entry = self
            .store
            .write(move |tx| {
                if let Some(job) = records.queue().job_entry_of_space(tx, &space)? {
                    return Ok(job.entry);
                }
                let spaces = records.spaces();
                spaces.record_pooled_job_space(tx, &id, (&space, &name, number))?;
                records.queue().queue_job(tx, &id, &job, &space)?;
                let queued = records.queue().job_entry_of_space(tx, &space)?;
                Ok(queued.context("the job's entry names its space")?.entry)
            })
            .await?;
        daemon.queue().wake_admission();
        Ok(entry)
    }

    /// Where the job this machine claimed in `space` stands here.
    pub async fn claimed_job(&self, space: &SpaceId) -> Result<ClaimedHere> {
        let (records, space) = (self.records.clone(), space.clone());
        let (entry, claimed) = self
            .store
            .read(move |db| {
                let entry = records.queue().job_entry_of_space(db, &space)?;
                let claims = super::claimed::claims(db.state());
                let claim = claims.into_iter().find(|claim| claim.workspace_id == space);
                Ok((entry, claim.map(|claim| claim.launched_at.is_some())))
            })
            .await?;
        Ok(match (entry, claimed) {
            (Some(job), _)
                if job.state == QueueState::Queued && self.jobs.permits_busy(&job.repository) =>
            {
                ClaimedHere::Held
            }
            (Some(_), _) | (None, Some(false)) => ClaimedHere::Waiting,
            (None, Some(true)) => ClaimedHere::Started,
            (None, None) => ClaimedHere::Gone,
        })
    }

    /// Take the job of `space`, which waits in the queue here, out of it
    /// with its space, as this machine gives it back to the pool. Returns
    /// whether it still waited: one admission took meanwhile stays.
    pub async fn drop_claimed_job(&self, space: &SpaceId) -> Result<bool> {
        let (records, space) = (self.records.clone(), space.clone());
        self.store
            .write(move |tx| {
                let Some(job) = records.queue().job_entry_of_space(tx, &space)? else {
                    return Ok(false);
                };
                if job.state != QueueState::Queued {
                    return Ok(false);
                }
                let deleted = records.queue().delete_waiting_entry(tx, &job.entry)?;
                if deleted {
                    super::queue::remove_job_spaces(&*records, tx, [&space])?;
                }
                Ok(deleted)
            })
            .await
    }
}

/// The repository of `origin` this machine registers, if any.
pub(super) async fn repository_of(daemon: &dyn Daemon, origin: &str) -> Result<Option<Repository>> {
    for repository in daemon.repositories().repositories().await? {
        let identity = shoal_git::origins().identity(&repository.source).await?;
        if identity.as_deref() == Some(origin) {
            return Ok(Some(repository));
        }
    }
    Ok(None)
}
