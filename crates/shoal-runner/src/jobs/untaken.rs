//! Such a runner keeps no run for its job's cost: it used nothing a run does.
use shoal_protocol::agent_ends::EndCause;
use std::collections::HashSet;

use anyhow::{Context, Result};
use shoal_forge::ci::runner::{JobTaker, RegisteredRunner, RunnerRequests, took_job};
use shoal_forge_types::ForgeRepo;
use shoal_ids::repository_ids::RepositoryId;

use super::ClaimedJob;
use crate::{Runner, daemon::Daemon, log};
use shoal_daemon_base::jobs::JobStop;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Take {
    Ours,
    NotOurs,
    /// A runner holds the job's task, which the forge names no runner of yet.
    Unnamed,
}

fn awaits_taker(job: &ClaimedJob, listed: &HashSet<String>) -> bool {
    job.execution_id.is_some() && !listed.contains(&job.job.job.handle) && !job.taken
}

impl Runner {
    /// A job whose taker cannot be read, or whose runner cannot be stopped, is
    /// checked again on the next poll.
    pub(super) async fn end_untaken_jobs(
        &self,
        daemon: &dyn Daemon,
        repository_id: &RepositoryId,
        forge: &ForgeRepo,
        ours: &RegisteredRunner,
        listed: &HashSet<String>,
    ) -> Result<()> {
        for job in self.claimed_jobs().await? {
            if job.repository_id != *repository_id || !awaits_taker(&job, listed) {
                continue;
            }
            let ended = async {
                if self.taken_elsewhere(forge, &job, ours).await? {
                    self.end_untaken_job(daemon, &job).await?;
                }
                anyhow::Ok(())
            };
            if let Err(error) = ended.await {
                log!("runner: {}: {error:#}", job.job.job.name);
            }
        }
        Ok(())
    }

    /// Records a take by `ours`.
    async fn taken_elsewhere(
        &self,
        forge: &ForgeRepo,
        job: &ClaimedJob,
        ours: &RegisteredRunner,
    ) -> Result<bool> {
        let account = self.forges.user_account();
        Ok(match forge.job_taker(&account, &job.job.job).await? {
            JobTaker::Waiting | JobTaker::Unnamed => false,
            JobTaker::Runner(uuid) if uuid == ours.uuid => {
                self.record_job_taken(&job.id).await?;
                false
            }
            JobTaker::Runner(_) | JobTaker::Nobody => true,
        })
    }

    async fn end_untaken_job(&self, daemon: &dyn Daemon, job: &ClaimedJob) -> Result<()> {
        self.discard_job_usage(&job.id).await?;
        daemon
            .stops()
            .stop_job_runner(&job.space_id, EndCause::JobUntaken)
            .await?;
        self.log_job_stop(job, JobStop::Untaken, "it had taken no job");
        Ok(())
    }

    /// Keeps nothing when its runner never took it, as one that found its job
    /// taken already and exited.
    pub(super) async fn keep_job_usage(&self, job: &ClaimedJob) -> Result<()> {
        if !self.job_usage_unkept(&job.id).await? {
            return Ok(());
        }
        if self.runner_took_job(job).await {
            self.record_job_usage(job).await
        } else {
            self.discard_job_usage(&job.id).await
        }
    }

    /// A runner registered for one job took one by its hook's report, and one
    /// that claimed its job by handle by the forge's word that this machine's
    /// runner took it. One the forge cannot be asked about counts as having
    /// taken none, as does one that ended before the forge names it, having run
    /// nothing of the job.
    async fn runner_took_job(&self, job: &ClaimedJob) -> bool {
        if job.runner_id.is_some() {
            return took_job(&self.job_directory(&job.id));
        }
        if job.taken {
            return true;
        }
        match self.claim_take(job).await {
            Ok(take) => take == Take::Ours,
            Err(error) => {
                log!("runner: {}: {error:#}", job.job.job.name);
                false
            }
        }
    }

    /// Who took the job a machine claimed by handle, by the forge's word.
    pub(super) async fn claim_take(&self, job: &ClaimedJob) -> Result<Take> {
        let registration = (self.runner_registration(&job.repository_id).await?)
            .context("the repository's runner is no longer registered")?;
        let ours = (registration.runner).context("the repository has no runner of its own")?;
        let forge = self.forges.forge(&registration.forge_repository).await?;
        let account = self.forges.user_account();
        Ok(match forge.job_taker(&account, &job.job.job).await? {
            JobTaker::Runner(uuid) if uuid == ours.uuid => Take::Ours,
            JobTaker::Runner(_) | JobTaker::Waiting | JobTaker::Nobody => Take::NotOurs,
            JobTaker::Unnamed => Take::Unnamed,
        })
    }
}

#[cfg(test)]
mod tests;
