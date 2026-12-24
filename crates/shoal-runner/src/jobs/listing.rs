use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::{QueueEntry, QueuedJob, Space},
    state::{QueueKind, QueueState},
};

use super::ClaimedJob;
use crate::{Runner, daemon::Daemon};

impl Runner {
    pub async fn attach_jobs(&self, daemon: &dyn Daemon, spaces: &mut [Space]) -> Result<()> {
        let claimed = self.linked_claimed_jobs(daemon).await?;
        for space in spaces {
            space.job = (claimed.iter())
                .find(|job| job.space_id == space.id)
                .map(|job| Box::new(job.job.clone()));
        }
        Ok(())
    }

    pub async fn space_job(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<Box<QueuedJob>>> {
        Ok(self
            .linked_claimed_jobs(daemon)
            .await?
            .into_iter()
            .find(|job| job.space_id == *id)
            .map(|job| Box::new(job.job)))
    }

    pub async fn linked_job_spaces(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Vec<Space>> {
        let mut spaces = Vec::new();
        for job in self.linked_claimed_jobs(daemon).await? {
            if !job.job.space_ids.contains(id) {
                continue;
            }
            // A job that ended meanwhile is gone with its space.
            let Ok(mut space) = daemon.spaces().space_by_id(&job.space_id).await else {
                continue;
            };
            space.usage = daemon.usage().workspace_usage(&space.id);
            space.job = Some(Box::new(job.job));
            spaces.push(space);
        }
        Ok(spaces)
    }

    pub async fn linked_waiting_jobs(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Vec<QueueEntry>> {
        let mut entries = self.linked_waiting_entries(daemon).await?;
        entries.retain(|entry| (entry.job.as_ref()).is_some_and(|job| job.space_ids.contains(id)));
        Ok(entries)
    }

    async fn linked_waiting_entries(&self, daemon: &dyn Daemon) -> Result<Vec<QueueEntry>> {
        let recorded = daemon.queue().job_entries()?;
        if !recorded
            .iter()
            .any(|entry| entry.state == QueueState::Queued)
        {
            return Ok(Vec::new());
        }
        let mut entries = daemon.queue().queue_entries().await?;
        entries.retain(|entry| entry.kind == QueueKind::Job && entry.state == QueueState::Queued);
        let spaces = daemon.spaces().present_spaces().await?;
        for entry in &mut entries {
            if let (Some(job), Some(repository)) =
                (entry.job.as_deref_mut(), entry.repository_id.as_ref())
            {
                self.relink_job(&spaces, repository, job).await;
            }
        }
        Ok(entries)
    }

    async fn linked_claimed_jobs(&self, daemon: &dyn Daemon) -> Result<Vec<ClaimedJob>> {
        let mut claimed = self.claimed_jobs().await?;
        if claimed.is_empty() {
            return Ok(claimed);
        }
        let spaces = daemon.spaces().present_spaces().await?;
        for job in &mut claimed {
            (self.relink_job(&spaces, &job.repository_id, &mut job.job)).await;
        }
        Ok(claimed)
    }
}
