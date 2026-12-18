//! The CI jobs this machine runs.
use crate::daemon::Manager;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::control::due_updates::RunnerJob;
use shoal_agents::daemon::Jobs;
use shoal_agents::queue::job_counts::JobActivity;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{model::RunningBuild, time::UnixTime};
use shoal_schedule::stopping::RunningJob;
use std::collections::{HashMap, HashSet};

impl Jobs for Manager {
    fn job_executions(&self) -> BoxFuture<'_, Result<HashMap<SpaceId, ExecutionId>>> {
        Box::pin(async {
            let jobs = self.runner.claimed_jobs().await?;
            Ok((jobs.into_iter())
                .filter_map(|job| Some((job.space_id, job.execution_id?)))
                .collect())
        })
    }

    fn running_jobs(&self) -> BoxFuture<'_, Result<Vec<RunningJob>>> {
        Box::pin(async {
            let jobs = self.runner.running_claims(self).await?;
            let now = UnixTime::now();
            Ok((jobs.into_iter())
                .map(|job| RunningJob {
                    space: job.space_id,
                    started: job.launched_at.unwrap_or(now),
                })
                .collect())
        })
    }

    fn runs_job<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(self.runner.runs_job(id))
    }

    fn job_directory<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Option<std::path::PathBuf>> {
        Box::pin(async move { self.runner.claimed_job_directory(id) })
    }

    fn job_spaces(&self) -> BoxFuture<'_, HashSet<SpaceId>> {
        Box::pin(self.runner.job_spaces())
    }

    fn job_activities(&self) -> BoxFuture<'_, Result<Vec<JobActivity>>> {
        Box::pin(self.job_activities())
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>> {
        Box::pin(self.runner.running_builds(self))
    }

    fn claimed_jobs(&self) -> BoxFuture<'_, Result<Vec<RunnerJob>>> {
        Box::pin(async {
            let jobs = self.runner.claimed_jobs().await?;
            Ok((jobs.into_iter())
                .map(|job| RunnerJob {
                    entry: job.id,
                    repository: job.repository_id,
                    job: job.job,
                    started: job.launched_at,
                })
                .collect())
        })
    }
}
