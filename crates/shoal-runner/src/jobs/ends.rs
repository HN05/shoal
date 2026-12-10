//! The end of a claimed job: once its runner's execution ends, however it
//! ended, its workspace and runner directory go.
use anyhow::Result;
use shoal_daemon_base::{
    alerts::{About, NewAlert},
    events::record_job_ended,
};
use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId};
use shoal_protocol::alerts::AlertKind;

use super::{ClaimedJob, overrun::ended_job};
use crate::{Runner, daemon::Daemon, log};

impl Runner {
    /// Remove the workspace of each claimed job whose execution ended, or
    /// that never started one and whose claim no longer runs, as after a
    /// daemon restart. A removal that fails is tried again on the next pass.
    pub async fn finish_ended_jobs(&self, daemon: &dyn Daemon) -> Result<()> {
        let jobs = self.claimed_jobs().await?;
        (self.jobs).keep_claimed(&jobs.iter().map(|job| job.id.clone()).collect());
        for job in jobs {
            let running = match &job.execution_id {
                Some(execution) => {
                    (daemon
                        .executions()
                        .job_execution_runs(&job.workspace_id, execution))
                    .await?
                }
                None if self.claiming(&job.id).await? => true,
                None => self.adopt_job_execution(daemon, &job).await?,
            };
            if running && !self.ended_overrun_job(daemon, &job).await {
                continue;
            }
            self.finish_job(daemon, &job).await?;
        }
        self.sweep_job_containers(daemon).await;
        self.remove_unclaimed_job_directories().await
    }

    /// Remove the containers of `job`, with their volumes and networks,
    /// logging a failure, which the sweep of job containers retries once
    /// the job has ended.
    pub(super) async fn remove_job_containers(&self, daemon: &dyn Daemon, job: &ClaimedJob) {
        let removed = (daemon.job_containers())
            .remove_job_containers(&job.workspace_id)
            .await;
        if let Err(error) = removed {
            log!("runner: the containers of {}: {error:#}", job.job.job.name);
        }
    }

    /// Remove the containers of every job no longer claimed, as a job whose
    /// runner or daemon crashed leaves them, logging a failure, which the
    /// next pass retries.
    async fn sweep_job_containers(&self, daemon: &dyn Daemon) {
        let swept = async {
            let claimed = self.claimed_jobs().await?;
            let live = (claimed.into_iter()).map(|job| job.workspace_id).collect();
            daemon.job_containers().sweep_job_containers(&live).await
        };
        if let Err(error) = swept.await {
            log!("runner: the containers of ended CI jobs: {error:#}");
        }
    }

    /// Have the runner end the job the ended execution `id` ran now, instead
    /// of on its next poll, so its workspace goes as soon as it can.
    pub async fn wake_runner_for_ended_job(&self, id: &ExecutionId) {
        let id = id.to_owned();
        let ran_job = self
            .store
            .read(move |db| {
                let claims = super::claimed::claims(db.state());
                Ok(super::claimed::runs_in(&claims, &id))
            })
            .await;
        // A failed lookup costs only a pass that finds nothing to do.
        if ran_job.unwrap_or(true) {
            self.jobs.wake();
        }
    }

    /// Finish the ended `job`. A removal that fails is told to the user and
    /// tried again on the next pass.
    async fn finish_job(&self, daemon: &dyn Daemon, job: &ClaimedJob) -> Result<()> {
        self.keep_job_usage(job).await?;
        if job.execution_id.is_some() {
            self.remove_job_containers(daemon, job).await;
            self.stop_job_leftovers(daemon, job).await;
        }
        if let Err(error) = self.delete_job_runner(job).await {
            log!("runner: {error:#}");
        }
        if let Err(error) = daemon
            .workspaces()
            .remove_job_workspace(&job.workspace_id)
            .await
        {
            let message = format!(
                "The workspace of the ended CI job {} could not be removed: {error:#}",
                job.job.job.name
            );
            let alert = NewAlert::shoal(AlertKind::RunnerFailed, About::default(), message);
            self.notifications.notify_user(alert).await;
        }
        Ok(())
    }

    /// Stop what the steps of the ended `job` left running in its
    /// workspace, naming it in the workspace's log; a stop that fails is
    /// logged, and the workspace's removal stops what it left.
    async fn stop_job_leftovers(&self, daemon: &dyn Daemon, job: &ClaimedJob) {
        let stopped = match daemon.stops().stop_job_processes(&job.workspace_id).await {
            Ok(stopped) if stopped.is_empty() => return,
            Ok(stopped) => stopped,
            Err(error) => {
                log!("runner: {}: {error:#}", job.job.job.name);
                return;
            }
        };
        let (name, run) = (job.job.job.name.clone(), job.job.run.url.to_string());
        let reason = "its steps left processes running".to_owned();
        let ended = ended_job(name, run, reason, stopped);
        record_job_ended(&self.store, &job.workspace_id, ended).await;
    }

    /// Whether Shoal ended `job`, whose runner outlived its run; a job it
    /// could not end, or whose run could not be read, is tried again on a
    /// later pass.
    async fn ended_overrun_job(&self, daemon: &dyn Daemon, job: &ClaimedJob) -> bool {
        (self.end_overrun_job(daemon, job).await).unwrap_or_else(|error| {
            log!("runner: {}: {error:#}", job.job.job.name);
            false
        })
    }

    /// Record the execution running in the workspace of `job`, whose claim
    /// a restart cut short after its command started but before its
    /// execution was recorded, returning whether there is one.
    async fn adopt_job_execution(&self, daemon: &dyn Daemon, job: &ClaimedJob) -> Result<bool> {
        let Some(execution) = daemon
            .executions()
            .workspace_execution(&job.workspace_id)
            .await?
        else {
            return Ok(false);
        };
        self.record_job_execution(&job.id, execution).await?;
        Ok(true)
    }

    /// Delete the runner's directory of each job no longer claimed, however
    /// its workspace went; one that cannot be deleted is tried again on the
    /// next pass.
    async fn remove_unclaimed_job_directories(&self) -> Result<()> {
        let parent = self.paths.state.join("runner");
        let entries = match std::fs::read_dir(&parent) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let entry = entry?;
            let id = QueueEntryId::from(entry.file_name().to_string_lossy().into_owned());
            // Checked for each directory, under the lock a claim writes its
            // files with, so a claim recorded or begun meanwhile keeps them.
            let _files = self.jobs.job_files().await;
            if self.job_claimed(&id).await? {
                continue;
            }
            if let Err(error) = std::fs::remove_dir_all(entry.path()) {
                log!("runner: {}: {error:#}", entry.path().display());
            }
        }
        Ok(())
    }

    /// Whether the job `id` is being claimed or its claim is recorded.
    async fn job_claimed(&self, id: &QueueEntryId) -> Result<bool> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                let recorded = super::claimed::records::get(db.state(), &id).is_some();
                Ok(recorded || super::claiming(db.state(), &id))
            })
            .await
    }
}

#[cfg(test)]
mod tests;
