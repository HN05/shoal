use anyhow::Result;
use shoal_daemon_base::{
    alerts::{About, NewAlert},
    events::record_job_ended,
};
use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId};
use shoal_protocol::alerts::AlertKind;

use super::{ClaimedJob, overrun::ended_job, stuck::Failure};
use crate::{Runner, daemon::Daemon, log};

impl Runner {
    /// Also removes the workspace of a claimed job that never started an
    /// execution and whose claim no longer runs, as after a daemon restart. A
    /// removal that fails is tried again on the next pass.
    pub async fn finish_ended_jobs(&self, daemon: &dyn Daemon) -> Result<()> {
        let jobs = self.claimed_jobs().await?;
        (self.jobs).keep_claimed(&jobs.iter().map(|job| job.id.clone()).collect());
        for job in jobs {
            match self.finish_if_ended(daemon, &job).await {
                Ok(()) => self.jobs.stuck.passed(&job.id),
                Err(error) => self.tell_stuck_job(&job, &error).await,
            }
        }
        self.sweep_job_containers(daemon).await;
        self.remove_unclaimed_job_directories().await
    }

    /// A job that fails here keeps its claim, and the slot it holds, until a
    /// later pass gets through.
    async fn finish_if_ended(&self, daemon: &dyn Daemon, job: &ClaimedJob) -> Result<()> {
        let running = match &job.execution_id {
            Some(execution) => {
                let place = self.job_place(daemon, job).await?;
                (daemon.executions().job_execution_runs(&place, execution)).await?
            }
            None if self.claiming(&job.id).await? => true,
            None => self.adopt_job_execution(daemon, job).await?,
        };
        if running && !self.ended_overrun_job(daemon, job).await {
            return Ok(());
        }
        if super::lock(&self.jobs.disk_stops).contains_key(&job.id) {
            return Ok(());
        }
        self.finish_job(daemon, job).await
    }

    /// The user hears of a job once until it gets through, and the log names
    /// each new error.
    async fn tell_stuck_job(&self, job: &ClaimedJob, error: &anyhow::Error) {
        let name = &job.job.job.name;
        let failure = self.jobs.stuck.failed(&job.id, format!("{error:#}"));
        if failure != Failure::Repeated {
            log!("runner: {name}: {error:#}");
        }
        if failure != Failure::New {
            return;
        }
        let message = format!(
            "The CI job {name} of {} could not be ended: {error:#}. Its space {} keeps its place \
             on this machine until that error clears and a later pass of the runner ends it.",
            job.job.run.url, job.space_id
        );
        let alert = NewAlert::shoal(AlertKind::RunnerFailed, About::default(), message);
        self.notifications.notify_user(alert).await;
    }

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

    /// A removal that fails is told to the user and tried again on the next
    /// pass.
    async fn finish_job(&self, daemon: &dyn Daemon, job: &ClaimedJob) -> Result<()> {
        self.keep_job_usage(job).await?;
        if job.execution_id.is_some() {
            // Its record keeps what is left for the sweep to remove.
            if let Err(error) = self.finish_job_containers(daemon, job).await {
                log!("runner: the containers of {}: {error:#}", job.job.job.name);
            }
            self.stop_job_leftovers(daemon, job).await;
        }
        if let Err(error) = self.delete_job_runner(job).await {
            log!("runner: {error:#}");
        }
        if let Err(error) = daemon
            .workspaces()
            .remove_claimed_space(&job.space_id)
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

    /// A stop that fails is logged, and the workspace's removal stops what it
    /// left.
    async fn stop_job_leftovers(&self, daemon: &dyn Daemon, job: &ClaimedJob) {
        let stopped = match daemon.stops().stop_job_processes(&job.space_id).await {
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
        record_job_ended(&self.store, &job.space_id, ended).await;
    }

    /// A job it could not end, or whose run could not be read, is tried again
    /// on a later pass.
    async fn ended_overrun_job(&self, daemon: &dyn Daemon, job: &ClaimedJob) -> bool {
        (self.end_overrun_job(daemon, job).await).unwrap_or_else(|error| {
            log!("runner: {}: {error:#}", job.job.job.name);
            false
        })
    }

    /// A restart cut the claim short after its command started but before its
    /// execution was recorded. Returns whether there is one.
    async fn adopt_job_execution(&self, daemon: &dyn Daemon, job: &ClaimedJob) -> Result<bool> {
        let Some(execution) = daemon.executions().space_execution(&job.space_id).await? else {
            return Ok(false);
        };
        self.record_job_execution(&job.id, execution).await?;
        Ok(true)
    }

    /// A directory that cannot be deleted is tried again on the next pass.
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
