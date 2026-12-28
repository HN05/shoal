use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::{FutureExt as _, future::join_all};
use shoal_daemon_base::{events::record_job_ended, jobs::JobStop};
use shoal_forge::ci::runner::{RunnerRequests, reported_run};
use shoal_forge_types::{
    items::reference::ItemRef,
    numbers::{JobId, RunId},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    agent_ends::EndCause, hub::pool::JobLowerBound, model::QueuedJob, time::UnixTime,
};

use super::{ClaimedJob, overrun::ended_job, untaken::Take};
use crate::{Runner, daemon::Daemon, log};
use records::StoppedJob;

/// How long a job to stop waits for its forge to name the job its runner
/// took, before it stops without a rerun. Only a runner registered for one
/// job asks; another's claim names its job.
const IDENTIFY_LIMIT: Duration = Duration::from_secs(10);

/// How long a job to stop waits for its forge to cancel it, before it
/// stops to fail there instead.
const CANCEL_LIMIT: Duration = Duration::from_secs(10);

/// How long the hub has to hear a job's lower bound as protection stops it, or
/// its rerun, before this machine goes on without it.
const TELL_LIMIT: Duration = Duration::from_secs(10);

struct TakenJob {
    run: ItemRef,
    run_id: RunId,
    id: JobId,
    handle: String,
    name: String,
}

impl TakenJob {
    /// The run is the one the forge listed `job` in, which a claim that could
    /// not read the run its runner took keeps.
    fn is(&self, job: &QueuedJob) -> bool {
        self.run_id == job.job.run && self.name == job.job.name
    }
}

impl Runner {
    pub async fn stop_job_to_rerun(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        cause: JobStop,
    ) -> Result<bool> {
        let Some(job) = self.space_claim(space).await? else {
            return Ok(false);
        };
        if !self.job_execution_recorded(daemon, &job).await? {
            return Ok(false);
        }
        let taken = self.identified_job(&job).await;
        let cut_off = taken.as_ref().ok().and_then(Option::as_ref);
        let (stopped, cancelled) =
            (self.interrupt_job(daemon, &job, cut_off, cause.clone())).await?;
        let end = EndCause::JobRerun {
            cause: Box::new(cause.clone().cause()),
        };
        let reason = end.to_string();
        (daemon.stops().stop_job_runner(&job.space_id, end)).await?;
        self.remove_stopped_job_containers(daemon, &job).await;
        let (name, run) = match &taken {
            Ok(Some(taken)) => (taken.name.clone(), taken.run.to_string()),
            Ok(None) | Err(_) => (job.job.job.name.clone(), job.job.run.url.to_string()),
        };
        self.log_job_stop(&job, cause.clone(), rerun_outcome(&taken, cancelled));
        match &taken {
            Ok(Some(taken)) => self.tell_cut_off(daemon, taken, &cause).await,
            Ok(None) => {}
            Err(error) => {
                (self.alert_not_rerun(daemon, (&name, &run), cause, error)).await;
            }
        }
        let event = ended_job(name, run, reason, stopped);
        record_job_ended(&self.store, &job.space_id, event).await;
        Ok(true)
    }

    /// Tells the hub before the rerun is recorded, so the rerun's estimate
    /// starts from that bound on every machine. A runner that took another job
    /// than the claimed one tells nothing: the claim's runs and bound say
    /// nothing of that job. A hub that does not hear it within [`TELL_LIMIT`]
    /// leaves the rerun to the machines' own estimates.
    async fn tell_lower_bound(&self, daemon: &dyn Daemon, job: &ClaimedJob, taken: &TakenJob) {
        if !taken.is(&job.job) {
            return;
        }
        let told = async {
            let Some(bytes) = self.lower_bound_at_stop(job).await? else {
                return Ok(());
            };
            let bound = JobLowerBound {
                run: taken.run.clone(),
                name: taken.name.clone(),
                bytes,
            };
            daemon.hub().tell_job_stopped(bound).await
        };
        let told = tokio::time::timeout(TELL_LIMIT, told)
            .await
            .unwrap_or_else(|_| Err(anyhow::anyhow!("the hub did not answer in time")));
        if let Err(error) = told {
            log!(
                "runner: the hub did not hear the lower bound of {} of run {}: {error:#}",
                taken.name,
                taken.run
            );
        }
    }

    pub async fn stop_jobs_to_rerun(&self, daemon: &dyn Daemon, cause: JobStop) {
        let jobs = match self.running_claims(daemon).await {
            Ok(jobs) => jobs,
            Err(error) => return log!("runner: running jobs unavailable for {cause}: {error:#}"),
        };
        let stops =
            (jobs.iter()).map(|job| self.stop_job_to_rerun(daemon, &job.space_id, cause.clone()));
        for (job, stopped) in jobs.iter().zip(join_all(stops).await) {
            if let Err(error) = stopped {
                log!(
                    "runner: {} not stopped for {cause}: {error:#}",
                    job.job.job.name
                );
            }
        }
        if let Err(error) = self.hand_over_cut_off_jobs(daemon).await {
            log!("runner: the jobs cut off by {cause} rerun from here: {error:#}");
        }
        if let Err(error) = self.rerun_recorded_jobs(daemon).await {
            log!("runner: reruns after {cause}: {error:#}");
        }
    }

    /// Have the forge cancel only the job that `job`'s runner took, which
    /// `cause`, a signal that ends its wrapper's session, cuts off. Records the
    /// run as cut short and the job to rerun; the wrapper then stops the
    /// runner. A job the forge does not name is left to fail there.
    pub(super) async fn cancel_job_to_rerun(
        &self,
        daemon: &dyn Daemon,
        job: &ClaimedJob,
        cause: JobStop,
    ) -> Result<()> {
        self.mark_job_cut_short(&job.id, cause.clone()).await?;
        let taken = match self.identified_job(job).await {
            Ok(Some(taken)) => taken,
            Ok(None) => {
                self.log_job_stop(job, cause, UNTAKEN);
                return Ok(());
            }
            Err(error) => {
                self.log_job_stop(job, cause.clone(), UNKNOWN);
                let (name, run) = (&job.job.job.name, job.job.run.url.to_string());
                self.alert_not_rerun(daemon, (name, &run), cause, &error)
                    .await;
                return Ok(());
            }
        };
        self.record_job_rerun(daemon, job, &taken, cause.clone())
            .await?;
        self.tell_cut_off(daemon, &taken, &cause).await;
        let cancelled = self.cancel_stopping_job(job, &taken).await;
        self.log_job_stop(job, cause, retry_outcome(cancelled));
        Ok(())
    }

    /// A claim with a recorded execution runs whatever its removal waits for.
    pub async fn running_claims(&self, daemon: &dyn Daemon) -> Result<Vec<ClaimedJob>> {
        let mut running = Vec::new();
        for job in self.claimed_jobs().await? {
            if self.job_execution_recorded(daemon, &job).await? {
                running.push(job);
            }
        }
        Ok(running)
    }

    async fn identified_job(&self, job: &ClaimedJob) -> Result<Option<TakenJob>> {
        tokio::time::timeout(IDENTIFY_LIMIT, self.taken_job(job))
            .await
            .unwrap_or_else(|_| Err(anyhow::anyhow!("its forge did not answer in time")))
    }

    /// Before it signals anything, it records the run as cut short and `taken`,
    /// when known, as to rerun for `cause`, after telling the hub its lower
    /// bound where protection stops it. That record outlives a failed stop or a
    /// daemon that exits. A stop another lifecycle operation refuses records,
    /// tells and cancels nothing.
    async fn interrupt_job(
        &self,
        daemon: &dyn Daemon,
        job: &ClaimedJob,
        taken: Option<&TakenJob>,
        cause: JobStop,
    ) -> Result<(Vec<shoal_protocol::events::StoppedProcess>, bool)> {
        let mut cancelled = false;
        let first = async {
            self.mark_job_cut_short(&job.id, cause.clone()).await?;
            if let Some(taken) = taken {
                if let JobStop::Overload(_) = cause {
                    self.tell_lower_bound(daemon, job, taken).await;
                }
                self.record_job_rerun(daemon, job, taken, cause).await?;
                cancelled = self.cancel_stopping_job(job, taken).await;
            }
            Ok(())
        };
        let stopped = (daemon
            .stops()
            .interrupt_job_processes(&job.space_id, first.boxed()))
        .await?;
        Ok((stopped, cancelled))
    }

    /// Cancels before the runner is stopped, so its report of the stop does not
    /// fail the job. A forge that cannot, or does not answer within
    /// [`CANCEL_LIMIT`], leaves the job to fail.
    async fn cancel_stopping_job(&self, job: &ClaimedJob, taken: &TakenJob) -> bool {
        let cancel = async {
            let forge = self.forges.item_forge(&taken.run).await?;
            let registration = self.runner_registration(&job.repository_id).await?;
            let runner = registration.and_then(|registration| registration.runner);
            (forge.cancel_runner_job(&self.forges.user_account(), runner.as_ref(), taken.id)).await
        };
        let cancelled = tokio::time::timeout(CANCEL_LIMIT, cancel)
            .await
            .unwrap_or_else(|_| Err(anyhow::anyhow!("its forge did not answer in time")));
        cancelled.unwrap_or_else(|error| {
            log!(
                "runner: cancel of {} of run {}: {error:#}",
                taken.name,
                taken.run
            );
            false
        })
    }

    /// The job runs whatever its claim's removal waits for.
    async fn job_execution_recorded(&self, daemon: &dyn Daemon, job: &ClaimedJob) -> Result<bool> {
        match &job.execution_id {
            Some(execution) => daemon.executions().execution_recorded(execution).await,
            None => Ok(false),
        }
    }

    /// The run and job that `job`'s runner runs. The run is the one the runner
    /// reported, which the claim may not name yet. The job is the claim's,
    /// where the forge hands the runner that job and says this machine's runner
    /// took it, or else the one the forge says the single-job runner took. A
    /// claimed job no runner of ours took is none: it still waits for any
    /// runner, which a later cancel of its run must not bring back. A job the
    /// forge does not name is an error: rerunning a guess could rerun an
    /// unrelated failure.
    async fn taken_job(&self, job: &ClaimedJob) -> Result<Option<TakenJob>> {
        let forge = self.forges.item_forge(&job.job.run.url).await?;
        let reported = reported_run(&self.job_directory(&job.id))?;
        let run_id = reported.map_or(job.job.job.run, |took| took.run);
        let run = match run_id == job.job.job.run {
            true => job.job.run.url.clone(),
            false => forge.run_page(run_id)?,
        };
        let Some(runner) = job.runner_id else {
            let take = match job.taken {
                true => Take::Ours,
                false => self.claim_take(job).await?,
            };
            match take {
                Take::Ours => {}
                Take::NotOurs => return Ok(None),
                Take::Unnamed => bail!("the forge names no runner of the task its job runs as yet"),
            }
            return Ok(Some(TakenJob {
                run,
                run_id,
                id: job.job.job.id,
                handle: job.job.job.handle.clone(),
                name: job.job.job.name.clone(),
            }));
        };
        let taken = (forge
            .runner_job(&self.forges.user_account(), run_id, runner)
            .await)?
            .context("the forge names no job its runner took")?;
        Ok(Some(TakenJob {
            run,
            run_id,
            id: taken.id,
            handle: taken.handle,
            name: taken.name,
        }))
    }

    async fn record_job_rerun(
        &self,
        daemon: &dyn Daemon,
        job: &ClaimedJob,
        taken: &TakenJob,
        cause: JobStop,
    ) -> Result<()> {
        let stopped = StoppedJob {
            run: taken.run.clone(),
            id: taken.id,
            handle: Some(taken.handle.clone()),
            name: taken.name.clone(),
            repository_id: job.repository_id.clone(),
            stopped_at: UnixTime::now(),
            cut_off_by: cut_off_by(cause),
            source: self.source_of(daemon, job, taken).await,
        };
        self.store
            .write(move |tx| records::keep(tx, &stopped))
            .await
    }

    async fn alert_not_rerun(
        &self,
        daemon: &dyn Daemon,
        (name, run): (&str, &str),
        cause: JobStop,
        error: &anyhow::Error,
    ) {
        let message = format!(
            "CI job {name}, which Shoal stopped for {cause}, is not rerun, since the job its runner took is unknown: {error:#}"
        );
        self.tell_runner_needs(daemon, message, format!("Rerun it on its forge from {run}"))
            .await;
    }
}

/// None for a stop of load protection's.
fn cut_off_by(cause: JobStop) -> Option<String> {
    match cause {
        JobStop::Overload(_) => None,
        cause => Some(cause.to_string()),
    }
}

const UNTAKEN: &str = "not rerun, since its runner had taken no job";
const UNKNOWN: &str = "not rerun, since the job it took is unknown";

fn rerun_outcome(taken: &Result<Option<TakenJob>>, cancelled: bool) -> &'static str {
    match taken {
        Ok(Some(_)) => retry_outcome(cancelled),
        Ok(None) => UNTAKEN,
        Err(_) => UNKNOWN,
    }
}

fn retry_outcome(cancelled: bool) -> &'static str {
    match cancelled {
        true => "cancelled on its forge, automatic retry pending",
        false => "automatic retry pending",
    }
}

pub(crate) mod records;
mod reports;
mod retry;
#[cfg(test)]
mod tests;
