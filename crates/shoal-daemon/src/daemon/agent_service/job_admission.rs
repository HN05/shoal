//! The CI jobs waiting for the agent queue to admit them.
use crate::daemon::Manager;
use crate::model::QueuedJob;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::JobAdmission;
use shoal_daemon_base::jobs::JobCost;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::repository_ids::RepositoryId;

impl JobAdmission for Manager {
    fn wake_jobs(&self) {
        self.runner.jobs().wake();
    }

    fn job_permits_busy(&self, id: &RepositoryId) -> bool {
        self.runner.jobs().permits_busy(id)
    }

    fn job_claim_deferred(&self, repository: &RepositoryId, job: &QueuedJob) -> Option<usize> {
        (self.runner.jobs().deferrals()).ahead(repository, &job.job.handle)
    }

    fn job_cost<'a>(
        &'a self,
        id: &'a RepositoryId,
        job: &'a QueuedJob,
    ) -> BoxFuture<'a, Result<JobCost>> {
        Box::pin(self.runner.job_cost(id, job))
    }

    fn pass_over_job<'a>(
        &'a self,
        id: &'a QueueEntryId,
        repository: &'a RepositoryId,
        job: &'a QueuedJob,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.runner.pass_over_job(id, repository, job))
    }
}
