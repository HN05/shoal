use anyhow::{Context, Result};
use shoal_forge_types::{
    ForgeRepo,
    ci::{CiAction, run_action::Run, run_view::RunJob},
    items::reference::ItemRef,
    numbers::JobId,
};

use crate::{
    ci::{
        run_action::{Rerun, RunActionRequests, RunActionSteps, ensure_restarted},
        run_view::RunViewSteps,
        runs::{JobShapes, Runs},
    },
    transport::account::Account,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobRerun {
    Rerun,
    Unfinished,
    Settled,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetryPolicy {
    AfterRun,
    ByHandle,
}

#[derive(Debug, PartialEq, Eq)]
enum Decision {
    Wait,
    Retry,
    Settle,
}

impl RetryPolicy {
    fn decide(self, job: &RunJob, handle: Option<&str>) -> Result<Decision> {
        if self == Self::ByHandle {
            if !same_attempt(job, handle)? {
                return Ok(Decision::Settle);
            }
            if job.state.unfinished() {
                return Ok(Decision::Wait);
            }
        }
        Ok(if job.state.rerunnable() {
            Decision::Retry
        } else {
            Decision::Settle
        })
    }
}

fn same_attempt(job: &RunJob, handle: Option<&str>) -> Result<bool> {
    let Some(handle) = handle else {
        // A stop recorded before handles can only identify the first attempt.
        return Ok(job.attempt.context("the forge omitted the job attempt")? == 1);
    };
    let current = job
        .handle
        .as_deref()
        .context("the forge omitted the job handle")?;
    Ok(current == handle)
}

#[shoal_forge_derive::extension(pub StoppedJobRequests, pub(crate) StoppedJobSteps)]
impl ForgeRepo {
    pub async fn rerun_job(
        &self,
        account: &Account,
        url: &ItemRef,
        id: JobId,
        handle: Option<&str>,
    ) -> Result<JobRerun> {
        let run = self.find_run(account, url, CiAction::Rerun).await?;
        let policy = self.kind().stopped_job_retry();
        if policy == RetryPolicy::AfterRun && run.state.unfinished() {
            return Ok(JobRerun::Unfinished);
        }
        let jobs = self.jobs_of(account, &run).await?;
        let Some(job) = jobs.iter().find(|job| job.id == id) else {
            return Ok(JobRerun::Settled);
        };
        match policy.decide(job, handle)? {
            Decision::Wait => Ok(JobRerun::Unfinished),
            Decision::Settle => Ok(JobRerun::Settled),
            Decision::Retry => self.retry_attempt(account, &run, job, policy).await,
        }
    }

    async fn retry_attempt(
        &self,
        account: &Account,
        run: &Run,
        job: &RunJob,
        policy: RetryPolicy,
    ) -> Result<JobRerun> {
        let endpoint = self.kind().rerun_job_endpoint(job.id)?;
        (self.post(account, &endpoint).await)
            .with_context(|| format!("could not rerun job {}", job.name))?;
        if policy == RetryPolicy::ByHandle {
            let current = self.jobs_of(account, run).await?;
            ensure_restarted(&[Rerun::of(job)], &current)?;
        }
        Ok(JobRerun::Rerun)
    }
}

#[cfg(test)]
mod tests;
