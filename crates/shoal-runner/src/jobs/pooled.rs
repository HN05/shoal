use anyhow::{Context as _, Result};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    hub::pool::PooledTask,
    model::{QueuedJob, Repository},
    repository::OriginKey,
    state::QueueState,
};

use super::{host_labels, reports::takes_as_matched};
use crate::{Runner, daemon::Daemon};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimedHere {
    /// The job's entry waits in the queue, or its claim here has yet to launch
    /// its runner.
    Waiting,
    /// The job's entry waits while its repository's permit pool is full.
    Held,
    /// The job's runner launched, so the job stays this machine's.
    Started,
    Gone,
}

impl Runner {
    /// Answers whatever room the machine has.
    pub async fn runs_pooled_job(
        &self,
        daemon: &dyn Daemon,
        origin: &OriginKey,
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
        let runtime = self.job_runtime(daemon, &forge).await;
        let labels = host_labels(&settings.runner.labels, runtime.as_ref());
        if !takes_as_matched(&forge, &labels, &job.job.labels) {
            return Ok(false);
        }
        let state = self.store.state();
        Ok(!super::queue::passed_over(
            &state,
            &repository.id,
            &job.job.handle,
        ))
    }

    /// Without the job's repository here, the job stays linked as the pool
    /// links it.
    pub async fn pooled_job_here(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
    ) -> Result<(Option<RepositoryId>, QueuedJob)> {
        let mut job = task.job().context("the pooled task is a CI job")?.clone();
        let origin =
            (task.request.origin.as_ref()).context("a pooled job names its repository's origin")?;
        let Some(repository) = repository_of(daemon, origin).await? else {
            return Ok((None, job));
        };
        let present = daemon.spaces().present_spaces().await?;
        self.relink_job(&present, &repository.id, &mut job).await;
        Ok((Some(repository.id), job))
    }

    /// The job keeps when it arrived in the pool. Queues nothing when an earlier
    /// run here queued the job.
    pub async fn queue_claimed_job(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
    ) -> Result<QueueEntryId> {
        let (id, job) = self.pooled_job_here(daemon, task).await?;
        let id = id.context("this machine registers no repository of the job's origin")?;
        let records = self.records.clone();
        let (space, number) = (task.space.clone(), task.number);
        let arrived_at = task.queued_at;
        let name = task.name.clone();
        let entry = self
            .store
            .write(move |tx| {
                if let Some(job) = records.queue().job_entry_of_space(&tx.state(), &space) {
                    return Ok(job.entry);
                }
                let spaces = records.spaces();
                spaces.record_pooled_job_space(tx, &id, (&space, &name, number))?;
                records
                    .queue()
                    .queue_job(tx, &id, (&job, arrived_at), &space)?;
                let queued = records.queue().job_entry_of_space(&tx.state(), &space);
                Ok(queued.context("the job's entry names its space")?.entry)
            })
            .await?;
        daemon.queue().wake_admission();
        Ok(entry)
    }

    pub async fn claimed_job(&self, space: &SpaceId) -> Result<ClaimedHere> {
        let state = self.store.state();
        let entry = self.records.queue().job_entry_of_space(&state, space);
        let claims = super::claimed::claims(&state);
        let claim = claims.into_iter().find(|claim| claim.space_id == *space);
        let claimed = claim.map(|claim| claim.launched_at.is_some());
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

    pub async fn waiting_job(&self, space: &SpaceId) -> Result<Option<QueueEntryId>> {
        let job = (self.records.queue()).job_entry_of_space(&self.store.state(), space);
        let waiting = job.filter(|job| job.state == QueueState::Queued);
        Ok(waiting.map(|job| job.entry))
    }

    /// Returns whether it still waited: one admission took meanwhile stays.
    pub async fn drop_claimed_job(&self, space: &SpaceId) -> Result<bool> {
        let (records, space) = (self.records.clone(), space.clone());
        self.store
            .write(move |tx| {
                let Some(job) = records.queue().job_entry_of_space(&tx.state(), &space) else {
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

pub(super) async fn repository_of(
    daemon: &dyn Daemon,
    origin: &OriginKey,
) -> Result<Option<Repository>> {
    let repositories = daemon.repositories().repositories().await?;
    Ok(shoal_core::repository::with_origin(&repositories, origin).cloned())
}
