use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_daemon_base::stops::{StopPolicy, StopRequest};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use crate::daemon::Stops;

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

    fn cancel_removed_commands(&self, _: &SpaceId) {}
}

#[derive(Clone, Default)]
pub(crate) struct ReleasingGit {
    pub(crate) git: std::sync::Arc<tokio::sync::Mutex<Option<shoal_daemon_base::gates::Gate>>>,
}

impl Stops for ReleasingGit {
    fn forget_workspace_executions<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()> {
        Stopped.forget_workspace_executions(id)
    }

    fn forget_execution<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<()>> {
        Stopped.forget_execution(id)
    }

    fn stop_executions<'a>(
        &'a self,
        _: &'a SpaceId,
        _: StopPolicy,
        _: &'a StopRequest,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            drop(self.git.lock().await.take());
            Ok(())
        })
    }

    fn stop_space_agent_executions<'a>(
        &'a self,
        id: &'a SpaceId,
        request: &'a StopRequest,
    ) -> BoxFuture<'a, Result<()>> {
        Stopped.stop_space_agent_executions(id, request)
    }

    fn cancel_removed_commands(&self, id: &SpaceId) {
        Stopped.cancel_removed_commands(id);
    }
}
