//! The CI jobs, which run on the fixture's machine only where a test runs
//! one.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::model::RunningBuild;
use shoal_schedule::stopping::RunningJob;

use super::Recorded;
use crate::control::due_updates::RunnerJob;
use crate::daemon::Jobs;
use crate::queue::job_counts::JobActivity;

impl Jobs for Recorded {
    fn running_jobs(&self) -> BoxFuture<'_, Result<Vec<RunningJob>>> {
        let jobs = self.running_jobs.lock().unwrap();
        let jobs = (jobs.iter())
            .map(|job| RunningJob {
                space: job.space.clone(),
                started: job.started,
            })
            .collect();
        Box::pin(async { Ok(jobs) })
    }

    fn runs_job<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    fn job_directory<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Option<std::path::PathBuf>> {
        Box::pin(async { None })
    }

    fn job_spaces(&self) -> BoxFuture<'_, HashSet<SpaceId>> {
        let jobs = self.running_jobs.lock().unwrap();
        let spaces = (jobs.iter()).map(|job| job.space.clone()).collect();
        Box::pin(async { spaces })
    }

    fn job_activities(&self) -> BoxFuture<'_, Result<Vec<JobActivity>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn job_executions(&self) -> BoxFuture<'_, Result<HashMap<SpaceId, ExecutionId>>> {
        Absent.job_executions()
    }

    fn claimed_jobs(&self) -> BoxFuture<'_, Result<Vec<RunnerJob>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}
