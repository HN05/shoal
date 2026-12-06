//! The forge's waiting jobs as entries of the agent queue.
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::Result;
use shoal_core::git::default_branch::{self, DefaultBranchLookup};
use shoal_forge::ci::runner::RunnerRequests;
use shoal_forge_types::ci::runner::{JobRun, Trigger};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::{QueuedJob, Repository},
    space_names::SpaceName,
};
use shoal_refs::BranchName;

use super::{Registration, host_labels};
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
            let labels = host_labels(&settings.runner.labels);
            if let Err(error) = self
                .refresh_repository_jobs(daemon, &repository, &registration, &labels)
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
        labels: &[String],
    ) -> Result<()> {
        let forge = self.forges.forge(&registration.forge_repository).await?;
        let account = self.forges.user_account();
        let waiting = forge.waiting_jobs(&account, labels).await?;
        let listed: HashSet<String> = waiting.iter().map(|job| job.handle.clone()).collect();
        let (records, id) = (self.records.clone(), repository.id.clone());
        let known = self
            .store
            .write({
                let listed = listed.clone();
                move |tx| forget_unlisted_jobs(&*records, tx, &id, &listed)
            })
            .await?;
        self.jobs.deferrals.keep_listed(&repository.id, &listed);
        if let Some(ours) = &registration.runner {
            (self.end_untaken_jobs(daemon, &repository.id, &forge, ours, &listed)).await?;
        }
        let default_branch = default_branch::resolve(&repository.path, DefaultBranchLookup::Cached)
            .await
            .ok();
        // Asked once a poll, so a hub that does not answer holds it up once.
        let rank = tokio::sync::OnceCell::new();
        for job in waiting {
            if known.contains(&job.handle) {
                continue;
            }
            let ahead = *rank.get_or_init(|| self.job_rank(daemon, repository)).await;
            (self.jobs.deferrals).defer(&repository.id, &job.handle, ahead);
            let run = forge.job_run(&account, job.run).await?;
            let linked = self.link_job(daemon, &forge, &repository.id, job, run);
            let mut job = linked.await?;
            job.default_branch =
                on_branch(&job.run, default_branch.as_ref().map(BranchName::as_str));
            let (records, id) = (self.records.clone(), repository.id.clone());
            self.store
                .write(move |tx| queue_job(&*records, tx, &id, &job).map(drop))
                .await?;
        }
        (self.pass_over_superseded_jobs(daemon, &repository.id, &forge)).await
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
    let unlisted = records
        .queue()
        .forget_unlisted_job_entries(tx, repository_id, listed)?;
    super::queue::remove_job_spaces(records, tx, &unlisted.forgotten)?;
    let mut known = unlisted.kept;
    // The forge lists a claimed job until its runner takes it.
    let claims = super::claimed::claims(tx)?;
    known.extend(super::claimed::handles_of(&claims, repository_id).cloned());
    let passed = tx
        .prepare("SELECT handle FROM ci_passed_jobs WHERE repository_id=?1")?
        .query_map([repository_id], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    for handle in passed {
        if listed.contains(&handle) {
            known.insert(handle);
        } else {
            tx.execute(
                "DELETE FROM ci_passed_jobs WHERE repository_id=?1 AND handle=?2",
                rusqlite::params![repository_id, handle],
            )?;
        }
    }
    Ok(known)
}

#[cfg(test)]
mod tests;
