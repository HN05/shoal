//! The stops of CI jobs, which the fixture records for its tests to read.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{Absent, jobs::JobStop};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;

use super::Recorded;
use crate::daemon::JobStops;

impl JobStops for Recorded {
    fn stop_jobs_to_rerun(&self, why: JobStop) -> BoxFuture<'_, ()> {
        self.job_stops.lock().unwrap().push(why.to_string());
        Box::pin(async {})
    }

    fn wake_runner_for_ended_job<'a>(&'a self, _: &'a ExecutionId) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// No job runs in the space to cancel.
    fn cancel_job_in<'a>(
        &'a self,
        _: &'a SpaceSelector,
        _: JobStop,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(async { Ok(None) })
    }

    fn stop_job_for_overload<'a>(
        &'a self,
        id: &'a SpaceId,
        load: shoal_protocol::agent_ends::Load,
    ) -> BoxFuture<'a, Result<bool>> {
        Absent.stop_job_for_overload(id, load)
    }
}
