//! The stops of the CI jobs this machine runs.
use crate::daemon::Manager;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::JobStops;
use shoal_daemon_base::jobs::JobStop;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

impl JobStops for Manager {
    fn wake_runner_for_ended_job<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, ()> {
        Box::pin(self.runner.wake_runner_for_ended_job(id))
    }

    fn stop_jobs_to_rerun(&self, why: JobStop) -> BoxFuture<'_, ()> {
        Box::pin(self.runner.stop_jobs_to_rerun(self, why))
    }

    fn cancel_job_in<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        why: JobStop,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(self.runner.cancel_job_in(self, selector, why))
    }

    fn stop_job_for_overload<'a>(
        &'a self,
        id: &'a SpaceId,
        load: shoal_protocol::agent_ends::Load,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin((self.runner).stop_job_to_rerun(self, id, JobStop::Overload(load)))
    }
}
