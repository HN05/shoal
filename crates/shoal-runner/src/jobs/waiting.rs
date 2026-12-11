//! The forge's waiting jobs, which a poll reports to the hub's pool, or
//! queues here in no hub or one that does not answer.
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::Result;
use shoal_daemon_base::containers::JobRuntime;
use shoal_forge::ci::runner::RunnerRequests;
use shoal_forge_types::{
    ForgeRepo,
    ci::runner::{JobRun, Trigger, WaitingJob},
};
use shoal_git::default_branch::{self, DefaultBranchLookup};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::{QueuedJob, Repository},
    space_names::SpaceName,
};
use shoal_refs::BranchName;

use super::passed_over;
use super::{
    Registration, host_labels,
    reports::{Poll, Reported},
};
use crate::{Runner, daemon::Daemon, log};

impl Runner {
    /// Read the forge's waiting jobs while one could start, and every
    /// [`INTERVAL`](super::INTERVAL) while none can, so that new jobs show
    /// in the queue and those another runner took leave it.
    pub async fn poll_waiting_jobs(&self, daemon: &dyn Daemon) -> Result<()> {
        if self.jobs.waiting_jobs_due() || daemon.queue().job_could_start().await? {
            self.refresh_waiting_jobs(daemon).await?;
        }
        Ok(())
    }

    /// Bring the job entries of each repository whose runner is registered
    /// and enabled in line with the jobs its forge lists as waiting.
    pub async fn refresh_waiting_jobs(&self, daemon: &dyn Daemon) -> Result<()> {
        self.jobs.read_waiting_jobs();
        let config = self.config();
        let runtime = daemon.job_containers().job_runtime().await;
        for repository in daemon.repositories().repositories().await? {
            let settings = daemon
                .settings()
                .repository_settings_from(&config, &repository.id);
            let Ok(settings) = settings.await else {
                continue;
            };
            if !settings.runner.enabled {
                continue;
            }
            let Some(registration) = self.runner_registration(&repository.id).await? else {
                continue;
            };
            if let Err(error) = self
                .refresh_repository_jobs(
                    daemon,
                    &repository,
                    &registration,
                    (settings.runner.labels.as_slice(), runtime.as_ref()),
                )
                .await
            {
                let name = repository.display_name();
                log!("runner: the waiting jobs of {name}: {error:#}");
            }
        }
        Ok(())
    }

    async fn refresh_repository_jobs(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        registration: &Registration,
        (configured, runtime): (&[String], Option<&JobRuntime>),
    ) -> Result<()> {
        let forge = self.forges.forge(&registration.forge_repository).await?;
        let runtime = runtime.filter(|_| forge.runs_container_jobs());
        let labels = &host_labels(configured, runtime);
        let account = self.forges.user_account();
        let heard = daemon.hub().pool_revision_heard();
        let waiting = forge.waiting_jobs(&account, &labels.names).await?;
        let listed: HashSet<String> = waiting.iter().map(|job| job.handle.clone()).collect();
        let known = self.forget_unlisted(&repository.id, &listed).await?;
        self.jobs.reported.keep_listed(&repository.id, &listed);
        if let Some(ours) = &registration.runner {
            (self.end_untaken_jobs(daemon, &repository.id, &forge, ours, &listed)).await?;
        }
        // The jobs this machine neither queued, claimed nor passed over,
        // of which an earlier poll reported some.
        let unknown = (waiting.into_iter()).filter(|job| !known.contains(&job.handle));
        let unknown =
            (self.hold_back_jobs((repository, &forge), (labels, runtime), unknown.collect()))
                .await?;
        let (reported, new): (Vec<WaitingJob>, Vec<WaitingJob>) = (unknown.into_iter())
            .partition(|job| self.jobs.reported.knows(&repository.id, &job.handle));
        let fresh = (self.read_new_jobs(daemon, (repository, &forge), new)).await?;
        let poll = Poll {
            repository,
            forge: &forge,
            heard,
            labels,
            listed: &listed,
        };
        if self.report_poll(daemon, poll, &fresh).await == Reported::Local {
            let reported = self.jobs.reported.jobs(&repository.id, &reported);
            let unpooled = fresh.into_iter().chain(reported).collect();
            self.queue_new_jobs(&repository.id, unpooled).await?;
        }
        (self.pass_over_superseded_jobs(daemon, &repository.id, &forge)).await
    }

    /// Forget `repository`'s waiting job entries, with their spaces, that
    /// `listed` leaves out, returning the handles the runner still knows.
    async fn forget_unlisted(
        &self,
        repository: &RepositoryId,
        listed: &HashSet<String>,
    ) -> Result<HashSet<String>> {
        let (records, id, listed) = (self.records.clone(), repository.clone(), listed.clone());
        self.store
            .write(move |tx| forget_unlisted_jobs(&*records, tx, &id, &listed))
            .await
    }

    /// The jobs of `waiting`, which this machine sees for the first time,
    /// each with its run and the spaces here that run is for.
    async fn read_new_jobs(
        &self,
        daemon: &dyn Daemon,
        (repository, forge): (&Repository, &ForgeRepo),
        waiting: Vec<WaitingJob>,
    ) -> Result<Vec<QueuedJob>> {
        let account = self.forges.user_account();
        let default_branch = default_branch::resolve(&repository.path, DefaultBranchLookup::Cached)
            .await
            .ok();
        let mut fresh = Vec::new();
        for job in waiting {
            let run = forge.job_run(&account, job.run).await?;
            let linked = self.link_job(daemon, forge, &repository.id, job, run);
            let mut job = linked.await?;
            job.default_branch =
                on_branch(&job.run, default_branch.as_ref().map(BranchName::as_str));
            fresh.push(job);
        }
        Ok(fresh)
    }

    /// Queue `jobs` of `repository` here, each in a space of its own, as no
    /// hub's pool took the report of the poll that found them.
    async fn queue_new_jobs(&self, repository: &RepositoryId, jobs: Vec<QueuedJob>) -> Result<()> {
        for job in jobs {
            let (records, id) = (self.records.clone(), repository.clone());
            self.store
                .write(move |tx| queue_job(&*records, tx, &id, &job).map(drop))
                .await?;
        }
        Ok(())
    }
}

/// Queue `job` of `repository` in a space recorded for it, named after the
/// job, which its entry names from then on. Returns the space.
pub fn queue_job(
    records: &dyn crate::daemon::Records,
    tx: &Write<'_>,
    repository: &RepositoryId,
    job: &QueuedJob,
) -> Result<SpaceId> {
    let name = SpaceName::derive(&job.job.name, "ci");
    let space = records.spaces().record_job_space(tx, repository, &name)?;
    records.queue().queue_job(tx, repository, job, &space)?;
    Ok(space)
}

/// Whether `run` is on `branch`, the repository's default branch when known.
fn on_branch(run: &JobRun, branch: Option<&str>) -> bool {
    matches!(&run.trigger, Trigger::Branch(on) if Some(on.as_str()) == branch)
}

/// Forget `repository_id`'s waiting job entries that name no space, as an
/// earlier release queued them, so the poll queues their jobs again, each in
/// a space of its own.
fn forget_spaceless_jobs(
    records: &dyn crate::daemon::Records,
    tx: &Write<'_>,
    repository_id: &RepositoryId,
) -> Result<()> {
    let entries = records
        .queue()
        .waiting_job_entries(&tx.state(), repository_id)?;
    for entry in entries.into_iter().filter(|entry| entry.space.is_none()) {
        records.queue().remove_queue_entry(tx, &entry.id)?;
    }
    Ok(())
}

/// Drop `repository_id`'s waiting job entries, with their spaces, and
/// passed-over jobs whose handles the forge no longer lists among `listed`,
/// returning the handles the runner still knows: queued, starting, claimed
/// or passed over.
fn forget_unlisted_jobs(
    records: &dyn crate::daemon::Records,
    tx: &Write<'_>,
    repository_id: &RepositoryId,
    listed: &HashSet<String>,
) -> Result<HashSet<String>> {
    forget_spaceless_jobs(records, tx, repository_id)?;
    let unlisted = records
        .queue()
        .forget_unlisted_job_entries(tx, repository_id, listed)?;
    super::queue::remove_job_spaces(records, tx, &unlisted.forgotten)?;
    let mut known = unlisted.kept;
    // The forge lists a claimed job until its runner takes it.
    let claims = super::claimed::claims(&tx.state());
    known.extend(super::claimed::handles_of(&claims, repository_id).cloned());
    for handle in passed_over::handles(&tx.state(), repository_id) {
        if listed.contains(&handle) {
            known.insert(handle);
        } else {
            passed_over::forget(tx, repository_id, &handle);
        }
    }
    Ok(known)
}

#[cfg(test)]
mod tests;
