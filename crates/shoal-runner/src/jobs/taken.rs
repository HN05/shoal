//! The job that a runner registered for one job took, which the forge chose
//! and its job-started hook reports.
use super::claimed::records;
use anyhow::Result;
use shoal_forge::ci::runner::{RunnerRequests, TookRun, answer_took_run, reported_run, took_run};
use shoal_forge_types::{
    ForgeRepo,
    ci::runner::{JobRun, WaitingJob},
    items::reference::ItemRef,
    numbers::{RunId, RunnerId},
};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::model::QueuedJob;

use super::ClaimedJob;
use crate::{Runner, daemon::Daemon, log};

impl Runner {
    /// Follow each running job whose runner reported the run of the job it
    /// took and has no answer yet. One whose report cannot be read or
    /// answered is tried again on the next pass.
    pub async fn follow_taken_jobs(&self, daemon: &dyn Daemon) -> Result<()> {
        for job in self.claimed_jobs().await? {
            let Some(runner) = job.runner_id else {
                continue;
            };
            let directory = self.job_directory(&job.id);
            let took = match took_run(&directory) {
                Ok(Some(took)) => took,
                Ok(None) => continue,
                Err(error) => {
                    log!("runner: {}: {error:#}", job.job.job.name);
                    continue;
                }
            };
            let answer = self
                .follow_taken_job(daemon, &job, runner, took)
                .await
                .map_err(|error| format!("Shoal could not move the job's workspace: {error:#}"));
            if let Err(reason) = &answer {
                log!("runner: {}: {reason}", job.job.job.name);
            }
            if let Err(error) = answer_took_run(&directory, answer) {
                log!("runner: {}: {error:#}", job.job.job.name);
            }
        }
        Ok(())
    }

    /// Record that `runner`, registered for `job` alone, took a job of the run
    /// `took` names. When its hook holds the job back, move the workspace to
    /// that run's commit first. Then name the job it took.
    async fn follow_taken_job(
        &self,
        daemon: &dyn Daemon,
        job: &ClaimedJob,
        runner: RunnerId,
        took: TookRun,
    ) -> Result<()> {
        let forge = self.forges.item_forge(&job.job.run.url).await?;
        let account = self.forges.user_account();
        let taken_run = self.taken_run(&forge, job, took.run).await?;
        let taken_job = WaitingJob {
            run: took.run,
            ..job.job.job.clone()
        };
        let linked = self
            .link_job(daemon, &forge, &job.repository_id, taken_job, taken_run)
            .await?;
        let mut record = with_claimed_bound(linked, &job.job);
        // Recorded first, so stopping the job cancels the run it belongs
        // to whatever fails next.
        self.record_taken_job(&job.id, &record).await?;
        // A job its hook let go on runs its steps already, in a checkout
        // they may change.
        if took.awaits {
            daemon
                .workspaces()
                .move_job_workspace(
                    &job.workspace_id,
                    &record.run.commit,
                    record.run.reference.as_deref(),
                )
                .await?;
        }
        // Only the run decides the commit; a job the forge does not name
        // keeps the claimed one's name.
        match forge.runner_job(&account, took.run, runner).await {
            Ok(Some(taken)) => {
                record.job = taken;
                record = with_claimed_bound(record, &job.job);
                self.record_taken_job(&job.id, &record).await?;
            }
            Ok(None) => {}
            Err(error) => log!("runner: {}: {error:#}", job.job.job.name),
        }
        Ok(())
    }

    /// The run with API ID `run` that the runner of `job` took a job of. One
    /// that cannot be read is still recorded by its URL, so stopping the job
    /// cancels it.
    async fn taken_run(&self, forge: &ForgeRepo, job: &ClaimedJob, run: RunId) -> Result<JobRun> {
        if run == job.job.job.run {
            return Ok(job.job.run.clone());
        }
        let error = match forge.job_run(&self.forges.user_account(), run).await {
            Ok(taken) => return Ok(taken),
            Err(error) => error,
        };
        let url = forge.run_page(run)?;
        // The bound is the claimed job's, of another run.
        let record = QueuedJob {
            run: JobRun {
                url,
                ..job.job.run.clone()
            },
            lower_bound: None,
            ..job.job.clone()
        };
        self.record_taken_job(&job.id, &record).await?;
        Err(error)
    }

    /// The web URL of the run `job`'s runner took a job of: the one it
    /// reported, which a claim read before the daemon followed the report
    /// does not name yet, else the claim's.
    pub fn reported_run_url(&self, forge: &ForgeRepo, job: &ClaimedJob) -> ItemRef {
        match reported_run(&self.job_directory(&job.id)) {
            Ok(Some(took)) if took.run != job.job.job.run => forge
                .run_page(took.run)
                .unwrap_or_else(|_| job.job.run.url.clone()),
            _ => job.job.run.url.clone(),
        }
    }

    async fn record_taken_job(&self, id: &QueueEntryId, job: &QueuedJob) -> Result<()> {
        let (id, job) = (id.to_owned(), job.clone());
        self.store
            .write(move |tx| records::amend(tx, &id, |claim| claim.job.job = job))
            .await
    }
}

/// `taken`, the job a runner took, with the lower bound of `claimed`, the
/// job it was registered for, where it is that job: of the same run and
/// name. A bound belongs to its job alone.
fn with_claimed_bound(mut taken: QueuedJob, claimed: &QueuedJob) -> QueuedJob {
    let same = taken.job.run == claimed.job.run && taken.job.name == claimed.job.name;
    taken.lower_bound = claimed.lower_bound.filter(|_| same);
    taken
}

#[cfg(test)]
mod tests;
