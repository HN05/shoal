//! The jobs the runner claimed, as it records them.
use anyhow::Result;
use shoal_forge_types::numbers::RunnerId;
use shoal_ids::{
    execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::model::QueuedJob;

use crate::{Runner, time::UnixTime};

#[derive(Debug, Clone)]
pub struct ClaimedJob {
    /// The ID its queue entry had.
    pub id: QueueEntryId,
    pub repository_id: RepositoryId,
    pub workspace_id: SpaceId,
    /// The execution running the forge's runner, once it started.
    pub execution_id: Option<ExecutionId>,
    pub launched_at: Option<UnixTime>,
    pub job: QueuedJob,
    /// The runner the forge registered for this job alone, if it did.
    pub runner_id: Option<RunnerId>,
    /// Whether the forge said this machine's runner took the job, which
    /// it claimed by handle.
    pub taken: bool,
}

impl Runner {
    pub async fn claimed_jobs(&self) -> Result<Vec<ClaimedJob>> {
        Ok(claims(&self.store.state()))
    }

    /// Whether the job claimed in the workspace `id` runs its steps in the
    /// workspace's containers, as a `[shoal, docker]` job does.
    pub fn job_in_workspace_containers(&self, id: &SpaceId) -> bool {
        let claims = claims(&self.store.state());
        in_workspace_containers(&claims, id)
    }

    /// Record `execution` as the one running the claimed job `id`'s
    /// runner, and when it launched.
    pub async fn record_job_execution(
        &self,
        id: &QueueEntryId,
        execution: ExecutionId,
    ) -> Result<()> {
        let (id, now) = (id.to_owned(), UnixTime::now());
        self.store
            .write(move |tx| {
                records::amend(tx, &id, |claim| {
                    claim.job.execution_id = Some(execution);
                    claim.job.launched_at.get_or_insert(now);
                })
            })
            .await
    }

    /// Record that the forge said this machine's runner took the claimed
    /// job `id`.
    pub(super) async fn record_job_taken(&self, id: &QueueEntryId) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |tx| records::amend(tx, &id, |claim| claim.job.taken = true))
            .await
    }
}

/// Whether the one of `claims` in the workspace `id` runs its steps in the
/// workspace's containers.
fn in_workspace_containers(claims: &[ClaimedJob], id: &SpaceId) -> bool {
    (claims.iter())
        .find(|claim| claim.workspace_id == *id)
        .is_some_and(|claim| shoal_protocol::model::in_workspace_containers(&claim.job.job.labels))
}

/// Whether one of `claims` runs its runner in the execution `id`.
pub(super) fn runs_in(claims: &[ClaimedJob], id: &ExecutionId) -> bool {
    claims
        .iter()
        .any(|claim| claim.execution_id.as_ref() == Some(id))
}

/// The handles of the jobs among `claims` that `repository` claimed.
pub(super) fn handles_of<'a>(
    claims: &'a [ClaimedJob],
    repository: &'a RepositoryId,
) -> impl Iterator<Item = &'a String> {
    (claims.iter())
        .filter(move |claim| claim.repository_id == *repository)
        .map(|claim| &claim.job.job.handle)
}

pub(super) fn claims(state: &shoal_store::State) -> Vec<ClaimedJob> {
    let claims = records::claims(state).into_iter();
    claims.map(|claim| claim.job).collect()
}

pub(crate) mod records;
#[cfg(test)]
mod tests;
