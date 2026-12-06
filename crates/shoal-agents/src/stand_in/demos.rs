//! The demos, none of which runs.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::execution_ids::ExecutionId;
use shoal_schedule::stopping::RunningDemo;

use super::Recorded;
use crate::daemon::Demos;

impl Demos for Recorded {
    fn running_demos(&self) -> BoxFuture<'_, Result<Vec<RunningDemo>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn reported_end<'a>(
        &'a self,
        execution: &'a ExecutionId,
        exit_code: Option<i32>,
    ) -> BoxFuture<'a, Option<i32>> {
        Absent.reported_end(execution, exit_code)
    }

    fn demo_execution_ending<'a>(&'a self, execution: &'a ExecutionId) -> BoxFuture<'a, ()> {
        let ended = &self.demo_executions_ended;
        ended.lock().unwrap().push(execution.clone());
        Box::pin(async {})
    }

    fn fail_demo_start<'a>(
        &'a self,
        execution: &'a ExecutionId,
        error: String,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.fail_demo_start(execution, error)
    }

    fn restart_demo_command<'a>(
        &'a self,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<bool>> {
        Absent.restart_demo_command(execution)
    }
}
