//! Stopping executions, for the tests whose executions run no process.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_daemon_base::stops::{StopPolicy, StopRequest};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use crate::daemon::Stops;

/// Executions that run no process, so that stopping one finds nothing to
/// stop.
pub(crate) struct Stopped;

impl Stops for Stopped {
    fn forget_workspace_executions<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn forget_execution<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<()>> {
        Stops::forget_execution(&Absent, id)
    }

    fn stop_executions<'a>(
        &'a self,
        _: &'a SpaceId,
        _: StopPolicy,
        _: &'a StopRequest,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn stop_space_agent_executions<'a>(
        &'a self,
        id: &'a SpaceId,
        request: &'a StopRequest,
    ) -> BoxFuture<'a, Result<()>> {
        Stops::stop_space_agent_executions(&Absent, id, request)
    }
}
