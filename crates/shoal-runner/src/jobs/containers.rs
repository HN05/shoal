//! The removal of CI jobs' containers. A job's claim records what the
//! removal deletes before it starts, so a removal cut short finishes on a
//! later pass.
use std::collections::HashSet;

use anyhow::Result;
use shoal_daemon_base::containers::JobContainerRemoval;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};

use super::{ClaimedJob, claimed::records};
use crate::{Runner, daemon::Daemon, log};

impl Runner {
    /// Remove the containers of `job`, with their volumes and networks:
    /// those the runtime lists, and those a removal cut short left.
    pub(super) async fn remove_job_containers(
        &self,
        daemon: &dyn Daemon,
        job: &ClaimedJob,
    ) -> Result<()> {
        let containers = daemon.job_containers();
        let listed = containers.job_container_removal(&job.workspace_id).await?;
        let removal = listed.merged(self.recorded_container_removal(&job.id));
        if removal.is_empty() {
            return Ok(());
        }
        self.record_container_removal(&job.id, Some(removal.clone()))
            .await?;
        containers.remove_job_containers(&removal).await?;
        self.record_container_removal(&job.id, None).await
    }

    fn recorded_container_removal(&self, id: &QueueEntryId) -> JobContainerRemoval {
        let claim = records::get(&self.store.state(), id);
        (claim.and_then(|claim| claim.container_removal)).unwrap_or_default()
    }

    async fn record_container_removal(
        &self,
        id: &QueueEntryId,
        removal: Option<JobContainerRemoval>,
    ) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |tx| records::amend(tx, &id, |claim| claim.container_removal = removal))
            .await
    }

    /// Remove the containers of every job no longer claimed, as a job whose
    /// runner or daemon crashed leaves them, logging a failure, which the
    /// next pass retries.
    pub(super) async fn sweep_job_containers(&self, daemon: &dyn Daemon) {
        if let Err(error) = self.remove_unclaimed_job_containers(daemon).await {
            log!("runner: the containers of ended CI jobs: {error:#}");
        }
    }

    async fn remove_unclaimed_job_containers(&self, daemon: &dyn Daemon) -> Result<()> {
        let containers = daemon.job_containers();
        // List before reading the claims: a job's claim is recorded before
        // its containers start, so a job listed here that no claim read
        // after holds has ended.
        let listed = containers.job_container_spaces().await?;
        let claimed = self.claimed_jobs().await?;
        for space in unclaimed_spaces(listed, &claimed) {
            log!("runner: removing the containers the ended CI job in {space} left");
            let removal = containers.job_container_removal(&space).await?;
            containers.remove_job_containers(&removal).await?;
        }
        Ok(())
    }
}

/// The spaces of `listed` that no job of `claimed` runs in.
fn unclaimed_spaces(listed: Vec<SpaceId>, claimed: &[ClaimedJob]) -> Vec<SpaceId> {
    let claimed: HashSet<&SpaceId> = claimed.iter().map(|job| &job.workspace_id).collect();
    (listed.into_iter())
        .filter(|space| !claimed.contains(space))
        .collect()
}

#[cfg(test)]
mod tests;
