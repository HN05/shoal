//! The CI jobs, none of which runs on the fixture's machine.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_schedule::stopping::RunningJob;

use super::Recorded;
use crate::capacity::Activity;
use crate::daemon::Jobs;

impl Jobs for Recorded {
    fn running_jobs(&self) -> BoxFuture<'_, Result<Vec<RunningJob>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn runs_job<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    fn job_workspaces(&self) -> BoxFuture<'_, HashSet<SpaceId>> {
        Box::pin(async { HashSet::new() })
    }

    fn job_activities(&self) -> BoxFuture<'_, Result<Vec<Activity>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn job_executions(&self) -> BoxFuture<'_, Result<HashMap<SpaceId, ExecutionId>>> {
        Absent.job_executions()
    }
}
