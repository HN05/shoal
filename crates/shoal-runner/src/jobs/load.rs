//! What the runner's jobs load the machine with, as admission counts it. A
//! job whose runner ended adds nothing, however long its workspace remains.
use std::time::Duration;

use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::model::QueuedJob;

use crate::{Runner, daemon::Daemon, time::UnixTime};
use shoal_daemon_base::jobs::JobCost;

/// A job starting or running, as admission counts it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JobLoad {
    /// How long ago its runner started; zero for one still starting, so it holds
    /// back the next start until it runs.
    pub age: Duration,
    /// What its runs are expected to use.
    pub cost: JobCost,
    /// What its workspace holds now, as its peaks count it.
    pub memory: Option<u64>,
    /// What of that its end frees no RAM of: what its workspace holds in
    /// swap and its active page cache; none where no slice reads it.
    pub outlasting: Option<u64>,
}

/// A job starting or running, as the records hold it.
struct ActiveJob {
    repository_id: RepositoryId,
    /// The workspace it runs in, once claimed.
    workspace_id: Option<SpaceId>,
    /// When its runner's execution started.
    launched_at: Option<UnixTime>,
    job: QueuedJob,
}

impl Runner {
    pub async fn job_loads(&self, daemon: &dyn Daemon) -> Result<Vec<JobLoad>> {
        let now = UnixTime::now();
        let mut loads = Vec::new();
        for job in self.starting_or_running_jobs().await? {
            loads.push(JobLoad {
                age: now.duration_since(job.launched_at.unwrap_or(now)),
                cost: self.job_cost(&job.repository_id, &job.job).await?,
                memory: (job.workspace_id.as_ref()).and_then(|id| workspace_memory(daemon, id)),
                outlasting: (job.workspace_id.as_ref())
                    .and_then(|id| workspace_outlasting(daemon, id)),
            });
        }
        Ok(loads)
    }

    /// The jobs admitted and not yet claimed, and the claimed jobs whose
    /// runner's execution is recorded, running or awaiting reattachment, or
    /// is still to start: under a claim that runs, or, after a restart cut
    /// one short, once its workspace runs an execution the next pass adopts.
    async fn starting_or_running_jobs(&self) -> Result<Vec<ActiveJob>> {
        let records = self.records.clone();
        let (admitted, claimed, executions) = self
            .store
            .read(move |tx| {
                let admitted = records.queue().admitted_jobs(tx.state())?;
                let executions = records.executions().recorded_executions(tx.state());
                let mut claimed = Vec::new();
                for job in super::claimed::claims(tx.state()) {
                    let claiming = super::claiming(tx.state(), &job.id);
                    claimed.push((job, claiming));
                }
                Ok((admitted, claimed, executions))
            })
            .await?;
        let claimed_ids: std::collections::HashSet<_> =
            claimed.iter().map(|(job, _)| job.id.clone()).collect();
        let starting = (admitted.into_iter())
            .filter(|(id, _, _)| !claimed_ids.contains(id))
            .map(|(_, repository_id, job)| ActiveJob {
                repository_id,
                workspace_id: None,
                launched_at: None,
                job,
            });
        let running = (claimed.into_iter())
            .filter(|(job, _)| {
                (job.execution_id.as_ref()).is_none_or(|id| executions.ids.contains(id))
            })
            .filter(|(job, claiming)| {
                let unlaunched =
                    job.execution_id.is_none() && !executions.spaces.contains(&job.workspace_id);
                !unlaunched || *claiming
            })
            .map(|(job, _)| ActiveJob {
                repository_id: job.repository_id,
                workspace_id: Some(job.workspace_id),
                launched_at: job.launched_at,
                job: job.job,
            });
        Ok(starting.chain(running).collect())
    }
}

/// What the job's workspace `id` holds now, as its peaks count it.
fn workspace_memory(daemon: &dyn Daemon, id: &SpaceId) -> Option<u64> {
    let usage = daemon.usage();
    let working_set = shoal_core::process::work_slice::space_working_set(id);
    held_memory(
        working_set.ok().flatten(),
        usage.workspace_usage(id).map(|usage| usage.memory_bytes),
        usage
            .workspace_containers(id)
            .map(|containers| containers.memory_bytes),
    )
}

/// The working set of the scopes the job's work runs in, with what its
/// containers hold, since they run in the runtime's own; or the latest
/// usage sample of the workspace, `sampled`, where it runs in none.
fn held_memory(
    working_set: Option<u64>,
    sampled: Option<u64>,
    containers: Option<u64>,
) -> Option<u64> {
    match working_set {
        Some(working_set) => Some(working_set.saturating_add(containers.unwrap_or_default())),
        None => sampled,
    }
}

/// What of what the workspace `id` holds its end frees no RAM of, none
/// where no slice reads it.
fn workspace_outlasting(daemon: &dyn Daemon, id: &SpaceId) -> Option<u64> {
    let scopes = shoal_core::process::work_slice::space_outlasting(id);
    let containers = daemon.usage().workspace_containers(id);
    outlasting(
        scopes.ok().flatten(),
        containers.map(|containers| containers.outlasting_bytes),
    )
}

/// What of its scopes' working set their end frees no RAM of, with what of
/// its containers' memory their removal frees none of: what they swapped
/// out and their active page cache.
fn outlasting(scopes: Option<u64>, containers: Option<u64>) -> Option<u64> {
    scopes.map(|scopes| scopes.saturating_add(containers.unwrap_or_default()))
}

#[cfg(test)]
mod tests;
