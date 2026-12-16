//! The runners a forge registers for one job each. Such a runner takes any
//! job its labels match, not only the claimed one.
use shoal_daemon_base::forge_access::ForgeAccess;
use std::{path::PathBuf, time::Duration};

use super::claimed::records;
use anyhow::Result;
use shoal_forge::ci::runner::{RunnerRequests, took_job};
use shoal_forge_types::numbers::RunnerId;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};

use super::ClaimedJob;
use crate::{Runner, log, time::UnixTime};

/// How long a runner may wait for the forge to give it a job before the
/// daemon asks whether one is left for it.
const IDLE_AFTER: Duration = Duration::from_secs(60);

impl Runner {
    pub fn job_directory(&self, id: &QueueEntryId) -> PathBuf {
        self.paths.state.join("runner").join(id)
    }

    /// The directory of the job claimed in the space `id`, if a claim
    /// names it.
    pub fn claimed_job_directory(&self, id: &SpaceId) -> Option<PathBuf> {
        let claims = super::claimed::claims(&self.store.state());
        let claim = claims.into_iter().find(|claim| claim.space_id == *id)?;
        Some(self.job_directory(&claim.id))
    }

    /// Keep `runner`, registered for the claimed job `id` alone, with its
    /// claim.
    pub async fn record_job_runner(&self, id: &QueueEntryId, runner: RunnerId) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |tx| records::amend(tx, &id, |claim| claim.job.runner_id = Some(runner)))
            .await
    }

    pub async fn delete_job_runner(&self, job: &ClaimedJob) -> Result<()> {
        let Some(runner) = job.runner_id else {
            return Ok(());
        };
        let forge = self.forges.item_forge(&job.job.run.url).await?;
        forge
            .delete_runner(&self.forges.user_account(), runner)
            .await
    }

    /// Delete each single-job runner that waited for a job, took none and has
    /// none left to take, so it exits and its workspace goes. One that cannot
    /// be checked is checked again on the next pass.
    pub async fn release_idle_runners(&self) -> Result<()> {
        let now = UnixTime::now();
        for job in self.claimed_jobs().await? {
            let (Some(runner), Some(launched)) = (job.runner_id, job.launched_at) else {
                continue;
            };
            let waited = now.duration_since(launched);
            if waited < IDLE_AFTER || took_job(&self.job_directory(&job.id)) {
                continue;
            }
            if let Err(error) = release_if_idle(&self.forges, &job, runner).await {
                log!("runner: {}: {error:#}", job.job.job.name);
            }
        }
        Ok(())
    }
}

/// Delete `runner`, registered for `job` alone, when it runs nothing and the
/// forge lists no job waiting for the labels it was registered with.
async fn release_if_idle(forges: &ForgeAccess, job: &ClaimedJob, runner: RunnerId) -> Result<()> {
    let forge = forges.item_forge(&job.job.run.url).await?;
    let account = forges.user_account();
    // A runner already gone exits by itself.
    let Some(state) = forge.runner_state(&account, runner).await? else {
        return Ok(());
    };
    if !state.busy
        && forge
            .waiting_jobs(&account, &state.labels)
            .await?
            .is_empty()
    {
        forge.delete_runner(&account, runner).await?;
    }
    Ok(())
}
