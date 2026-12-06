//! The demos executions run.
use crate::daemon::Manager;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Demos;
use shoal_ids::execution_ids::ExecutionId;
use shoal_schedule::stopping::RunningDemo;

impl Demos for Manager {
    fn running_demos(&self) -> BoxFuture<'_, Result<Vec<RunningDemo>>> {
        Box::pin(async {
            let demos = self.demos.list(self, None).await?;
            Ok((demos.into_iter())
                .map(|demo| RunningDemo {
                    execution: demo.execution_id,
                    space: demo.workspace_id,
                    started: demo.started_at,
                })
                .collect())
        })
    }

    fn reported_end<'a>(
        &'a self,
        execution: &'a ExecutionId,
        exit_code: Option<i32>,
    ) -> BoxFuture<'a, Option<i32>> {
        Box::pin(self.demos.reported_end(execution, exit_code))
    }

    fn demo_execution_ending<'a>(&'a self, execution: &'a ExecutionId) -> BoxFuture<'a, ()> {
        Box::pin(self.demos.execution_ending(self, execution))
    }

    fn fail_demo_start<'a>(
        &'a self,
        execution: &'a ExecutionId,
        error: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.demos.fail_start_of(execution, error))
    }

    fn restart_demo_command<'a>(
        &'a self,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.demos.restart_command(self, execution))
    }
}
