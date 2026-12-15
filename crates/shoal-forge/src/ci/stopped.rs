use anyhow::{Context, Result};
use shoal_forge_types::{ForgeRepo, ci::CiAction, items::reference::ItemRef, numbers::JobId};

use crate::{
    ci::{
        run_action::{RunActionRequests, RunActionSteps},
        run_view::RunViewSteps,
        runs::JobShapes,
    },
    transport::account::Account,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobRerun {
    Rerun,
    Unfinished,
    Settled,
}

#[shoal_forge_derive::extension(pub StoppedJobRequests)]
impl ForgeRepo {
    /// A later attempt of the job has an ID of its own, so a run without `id`
    /// needs no rerun of it.
    pub async fn rerun_job(&self, account: &Account, url: &ItemRef, id: JobId) -> Result<JobRerun> {
        let run = self.find_run(account, url, CiAction::Rerun).await?;
        if run.state.unfinished() {
            return Ok(JobRerun::Unfinished);
        }
        let jobs = self.jobs_of(account, &run).await?;
        let Some(job) = jobs.iter().find(|job| job.id == id) else {
            return Ok(JobRerun::Settled);
        };
        if !job.state.rerunnable() {
            return Ok(JobRerun::Settled);
        }
        let endpoint = self.kind().rerun_job_endpoint(job.id)?;
        (self.post(account, &endpoint).await)
            .with_context(|| format!("could not rerun job {}", job.name))?;
        Ok(JobRerun::Rerun)
    }
}

#[cfg(test)]
mod tests;
