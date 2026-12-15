//! Ending a CI job so it runs again elsewhere, and rerunning it once its run
//! has finished. `docs/reference/ci.md` says when Shoal does this.
use shoal_protocol::agent_ends::EndCause;
use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::{FutureExt as _, future::join_all};
use shoal_daemon_base::{
    alerts::{About, NewAlert},
    claims::{ClaimKind, Wanted},
    events::record_job_ended,
};
use shoal_forge::ci::{
    run_action::{JobRerun, RunActionRequests},
    runner::{RunnerRequests, reported_run},
};
use shoal_forge_types::{
    items::reference::ItemRef,
    numbers::{JobId, RunId},
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        pool::JobLowerBound,
        reruns::{CutOffJob, CutOffRerun},
    },
    model::QueuedJob,
    time::UnixTime,
};

use super::{ClaimedJob, overrun::ended_job};
use crate::{Runner, daemon::Daemon, log};
use records::StoppedJob;
use shoal_daemon_base::jobs::JobStop;

/// How long after its stop a job waits for its run to allow its rerun,
/// before Shoal gives the rerun up.
const PATIENCE: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a job to stop waits for its forge to name the job its runner
/// took, before it stops without a rerun. Only a runner registered for one
/// job asks; another's claim names its job.
const IDENTIFY_LIMIT: Duration = Duration::from_secs(10);

/// How long a job to stop waits for its forge to cancel it, before it
/// stops to fail there instead.
const CANCEL_LIMIT: Duration = Duration::from_secs(10);

/// How long a job that protection stops waits for the hub to hear its lower
/// bound, before it stops without it.
const TELL_LIMIT: Duration = Duration::from_secs(10);

/// A job a runner runs, as its forge names it.
struct TakenJob {
    run: ItemRef,
    /// The forge's ID of its run.
    run_id: RunId,
    id: JobId,
    name: String,
}

impl TakenJob {
    /// Whether this is `job`: the job of its run and name. The run is the
    /// one the forge listed `job` in, which a claim that could not read the
    /// run its runner took keeps.
    fn is(&self, job: &QueuedJob) -> bool {
        self.run_id == job.job.run && self.name == job.job.name
    }
}

impl StoppedJob {
    /// This job as the hub reruns it in this machine's place, none for one
    /// load protection stopped, which this machine reruns.
    fn cut_off(&self) -> Option<CutOffJob> {
        Some(CutOffJob {
            run: self.run.clone(),
            job: self.id,
            name: self.name.clone(),
            cut_off_by: self.cut_off_by.clone()?,
            stopped_at: self.stopped_at,
        })
    }
}

impl Runner {
    /// End the CI job in the workspace `space` for `cause` and record it to
    /// rerun once its run has finished. Returns whether a job ran there.
    pub async fn stop_job_to_rerun(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        cause: JobStop,
    ) -> Result<bool> {
        let Some(job) = self.workspace_claim(space).await? else {
            return Ok(false);
        };
        if !self.job_execution_recorded(daemon, &job).await? {
            return Ok(false);
        }
        let taken = self.identified_job(&job).await;
        let (stopped, cancelled) =
            (self.interrupt_job(daemon, &job, taken.as_ref().ok(), cause.clone())).await?;
        let end = EndCause::JobRerun {
            cause: Box::new(cause.clone().cause()),
        };
        let reason = end.to_string();
        (daemon.stops().stop_job_runner(&job.workspace_id, end)).await?;
        self.remove_stopped_job_containers(daemon, &job).await;
        let (name, run) = match &taken {
            Ok(taken) => (taken.name.clone(), taken.run.to_string()),
            Err(_) => (job.job.job.name.clone(), job.job.run.url.to_string()),
        };
        self.log_job_stop(&job, cause.clone(), rerun_outcome(taken.is_ok(), cancelled));
        if let Err(error) = taken {
            self.alert_not_rerun(&name, cause, &error, &run).await;
        }
        let event = ended_job(name, run, reason, stopped);
        record_job_ended(&self.store, &job.workspace_id, event).await;
        Ok(true)
    }

    /// Tell the hub's pool what `job`, whose runner took `taken`, needs at
    /// least as protection stops it, before its rerun is recorded, so the
    /// rerun's estimate starts from that bound on every machine. A runner
    /// that took another job than the claimed one tells nothing: the
    /// claim's runs and bound say nothing of that job. A hub that does not
    /// hear it within [`TELL_LIMIT`] leaves the rerun to the machines' own
    /// estimates.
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

    /// End every running CI job for `cause`, the machine's sleep or a
    /// shutdown, as [`Self::stop_job_to_rerun`] does. Then hand the hub the
    /// jobs cut off, and rerun those left whose runs have finished.
    pub async fn stop_jobs_to_rerun(&self, daemon: &dyn Daemon, cause: JobStop) {
        let jobs = match self.running_claims(daemon).await {
            Ok(jobs) => jobs,
            Err(error) => return log!("runner: running jobs unavailable for {cause}: {error:#}"),
        };
        let stops = (jobs.iter())
            .map(|job| self.stop_job_to_rerun(daemon, &job.workspace_id, cause.clone()));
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
        if let Err(error) = self.rerun_recorded_jobs().await {
            log!("runner: reruns after {cause}: {error:#}");
        }
    }

    /// Hand the hub the jobs a sleep or shutdown cut off, to rerun while this
    /// machine is away. Forget each one the hub keeps, so this machine never
    /// reruns it again.
    async fn hand_over_cut_off_jobs(&self, daemon: &dyn Daemon) -> Result<()> {
        let _rerunning = self.claims.take(Wanted::sole(ClaimKind::JobReruns)).await?;
        let stopped = self.stopped_jobs().await?;
        let cut_off: Vec<_> = (stopped.into_iter())
            .filter_map(|job| Some((job.cut_off()?, job)))
            .collect();
        let handed = cut_off.iter().map(|(handed, _)| handed.clone()).collect();
        if !daemon.hub().hand_cut_off_jobs(handed).await? {
            return Ok(());
        }
        for (_, job) in &cut_off {
            (self.forget_job_rerun(&job.run, job.id, &job.repository_id)).await?;
        }
        Ok(())
    }

    /// Have the forge cancel only the job that `job`'s runner took, which
    /// `cause`, a signal that ends its wrapper's session, cuts off. Records the
    /// run as cut short and the job to rerun; the wrapper then stops the
    /// runner. A job the forge does not name is left to fail there.
    pub(super) async fn cancel_job_to_rerun(&self, job: &ClaimedJob, cause: JobStop) -> Result<()> {
        self.mark_job_cut_short(&job.id, cause.clone()).await?;
        let taken = match self.identified_job(job).await {
            Ok(taken) => taken,
            Err(error) => {
                self.log_job_stop(job, cause.clone(), rerun_outcome(false, false));
                let (name, run) = (&job.job.job.name, job.job.run.url.to_string());
                self.alert_not_rerun(name, cause, &error, &run).await;
                return Ok(());
            }
        };
        self.record_job_rerun(job, &taken, cause.clone()).await?;
        let cancelled = self.cancel_stopping_job(job, &taken).await;
        self.log_job_stop(job, cause, rerun_outcome(true, cancelled));
        Ok(())
    }

    /// Rerun the jobs Shoal ended whose runs have finished, reading their
    /// runs as often as a running job's.
    pub async fn rerun_stopped_jobs(&self) -> Result<()> {
        if !self.jobs.take_reruns_read() {
            return Ok(());
        }
        self.rerun_recorded_jobs().await
    }

    /// The claimed jobs whose runner's execution is recorded, which run
    /// whatever their claims' removals wait for.
    pub async fn running_claims(&self, daemon: &dyn Daemon) -> Result<Vec<ClaimedJob>> {
        let mut running = Vec::new();
        for job in self.claimed_jobs().await? {
            if self.job_execution_recorded(daemon, &job).await? {
                running.push(job);
            }
        }
        Ok(running)
    }

    /// Rerun each recorded job whose run has finished, and tell the user of
    /// those a sleep or shutdown cut off. One caller runs at a time, so no job
    /// reruns twice.
    async fn rerun_recorded_jobs(&self) -> Result<()> {
        let _rerunning = self.claims.take(Wanted::sole(ClaimKind::JobReruns)).await?;
        let mut reran = Vec::new();
        for job in self.stopped_jobs().await? {
            let rerun = self.rerun(&job).await;
            if let (Ok(JobRerun::Rerun), Some(cause)) = (&rerun, &job.cut_off_by) {
                reran.push(format!("{} of {}, cut off by {cause}", job.name, job.run));
            }
            if self.rerun_settled(&job, rerun).await {
                (self.forget_job_rerun(&job.run, job.id, &job.repository_id)).await?;
            }
        }
        self.notify_reruns(&reran).await;
        Ok(())
    }

    /// The job the runner of `job` took, as its forge names it within
    /// [`IDENTIFY_LIMIT`], before it stops.
    async fn identified_job(&self, job: &ClaimedJob) -> Result<TakenJob> {
        tokio::time::timeout(IDENTIFY_LIMIT, self.taken_job(job))
            .await
            .unwrap_or_else(|_| Err(anyhow::anyhow!("its forge did not answer in time")))
    }

    /// Stop the processes of `job`'s workspace under its lifecycle, and have
    /// its forge cancel it. Returns the processes stopped and whether the forge
    /// cancelled the job.
    ///
    /// Before it signals anything, it records the run as cut short and
    /// `taken`, when known, as to rerun for `cause`, after telling the hub
    /// its lower bound where protection stops it. That record outlives a
    /// failed stop or a daemon that exits. A stop another lifecycle operation
    /// refuses records, tells and cancels nothing.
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
                self.record_job_rerun(job, taken, cause).await?;
                cancelled = self.cancel_stopping_job(job, taken).await;
            }
            self.record_stopping_job_containers(daemon, job).await;
            Ok(())
        };
        let stopped = (daemon
            .stops()
            .interrupt_job_processes(&job.workspace_id, first.boxed()))
        .await?;
        Ok((stopped, cancelled))
    }

    /// Have the forge cancel `taken`, which `job`'s runner runs, before the
    /// runner is stopped, so its report of the stop does not fail the job,
    /// returning whether it did. A forge that cannot, or does not answer
    /// within [`CANCEL_LIMIT`], leaves the job to fail.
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

    /// Whether the execution running `job`'s runner is still recorded, so
    /// the job runs, whatever its claim's removal waits for.
    async fn job_execution_recorded(&self, daemon: &dyn Daemon, job: &ClaimedJob) -> Result<bool> {
        match &job.execution_id {
            Some(execution) => daemon.executions().execution_recorded(execution).await,
            None => Ok(false),
        }
    }

    /// The run and job that `job`'s runner runs. The run is the one the runner
    /// reported, which the claim may not name yet. The job is the claim's,
    /// where the forge hands the runner that job, or else the one the forge
    /// says the single-job runner took. A job the forge does not name is an
    /// error: rerunning a guess could rerun an unrelated failure.
    async fn taken_job(&self, job: &ClaimedJob) -> Result<TakenJob> {
        let forge = self.forges.item_forge(&job.job.run.url).await?;
        // One read of the report names both the run and the job taken of it.
        let reported = reported_run(&self.job_directory(&job.id))?;
        let run_id = reported.map_or(job.job.job.run, |took| took.run);
        let run = match run_id == job.job.job.run {
            true => job.job.run.url.clone(),
            false => forge.run_page(run_id)?,
        };
        let Some(runner) = job.runner_id else {
            return Ok(TakenJob {
                run,
                run_id,
                id: job.job.job.id,
                name: job.job.job.name.clone(),
            });
        };
        let taken = (forge
            .runner_job(&self.forges.user_account(), run_id, runner)
            .await)?
            .context("the forge names no job its runner took")?;
        Ok(TakenJob {
            run,
            run_id,
            id: taken.id,
            name: taken.name,
        })
    }

    /// Record that the job `taken`, which `job`'s runner runs, is to rerun,
    /// having stopped for `cause`.
    async fn record_job_rerun(
        &self,
        job: &ClaimedJob,
        taken: &TakenJob,
        cause: JobStop,
    ) -> Result<()> {
        let stopped = StoppedJob {
            run: taken.run.clone(),
            id: taken.id,
            name: taken.name.clone(),
            repository_id: job.repository_id.clone(),
            stopped_at: UnixTime::now(),
            cut_off_by: cut_off_by(cause),
        };
        self.store
            .write(move |tx| records::keep(tx, &stopped))
            .await
    }

    async fn stopped_jobs(&self) -> Result<Vec<StoppedJob>> {
        Ok(records::stopped(&self.store.state()))
    }

    /// Have the forge rerun `job` as the user.
    async fn rerun(&self, job: &StoppedJob) -> Result<JobRerun> {
        let forge = self.forges.item_forge(&job.run).await?;
        (forge.rerun_job(&self.forges.user_account(), &job.run, job.id)).await
    }

    /// Rerun `job`, which another machine cut off and handed the hub, on its
    /// forge as the user once its run has finished. Says so instead when this
    /// machine has no login of the user's for the forge.
    pub async fn rerun_cut_off(&self, job: &CutOffJob) -> Result<CutOffRerun> {
        let forge = self.forges.item_forge(&job.run).await?;
        let account = self.forges.user_account();
        if !account.has_login(&forge) {
            return Ok(CutOffRerun::NoLogin);
        }
        Ok(match forge.rerun_job(&account, &job.run, job.job).await? {
            JobRerun::Rerun => CutOffRerun::Rerun,
            JobRerun::Unfinished => CutOffRerun::Unfinished,
            JobRerun::Settled => CutOffRerun::Settled,
        })
    }

    /// Whether `job` is done waiting, given what its `rerun` found: rerun,
    /// needing none, or past [`PATIENCE`], which tells the user.
    async fn rerun_settled(&self, job: &StoppedJob, rerun: Result<JobRerun>) -> bool {
        let (name, run) = (&job.name, &job.run);
        let expired = UnixTime::now().duration_since(job.stopped_at) >= PATIENCE;
        let failure = match rerun {
            Ok(JobRerun::Rerun) => {
                log!("runner: reran {name} of run {run}, which Shoal stopped");
                return true;
            }
            Ok(JobRerun::Settled) => return true,
            Ok(JobRerun::Unfinished) if !expired => return false,
            Ok(JobRerun::Unfinished) => "its run has not finished".to_owned(),
            Err(error) if !expired => {
                log!("runner: rerun of {name} of run {run}: {error:#}");
                return false;
            }
            Err(error) => format!("{error:#}"),
        };
        let message = format!(
            "CI job {name}, which Shoal stopped, was not rerun: {failure}; rerun {run} on its forge"
        );
        self.alert_runner_failed(message).await;
        true
    }

    async fn forget_job_rerun(
        &self,
        run: &ItemRef,
        id: JobId,
        repository: &RepositoryId,
    ) -> Result<()> {
        let (run, repository) = (run.clone(), repository.clone());
        self.store
            .write(move |tx| records::forget(tx, &run, id, &repository))
            .await
    }

    /// Tell the user of the jobs a sleep or shutdown cut off that `reran`
    /// names, if any.
    async fn notify_reruns(&self, reran: &[String]) {
        if reran.is_empty() {
            return;
        }
        let message = format!(
            "Reran CI jobs on their forges, where any runner can take them: {}",
            reran.join("; ")
        );
        let alert = NewAlert::shoal(AlertKind::JobsRerun, About::default(), message);
        self.notifications.notify_user(alert).await;
    }

    /// Tell the user that the job `name`, which Shoal stopped for `cause`,
    /// is not rerun, since the job its runner took is unknown for `error`.
    async fn alert_not_rerun(&self, name: &str, cause: JobStop, error: &anyhow::Error, run: &str) {
        let message = format!(
            "CI job {name}, which Shoal stopped for {cause}, is not rerun, since the job its runner took is unknown ({error:#}); rerun it on its forge from {run}"
        );
        self.alert_runner_failed(message).await;
    }

    async fn alert_runner_failed(&self, message: String) {
        let alert = NewAlert::shoal(AlertKind::RunnerFailed, About::default(), message);
        self.notifications.notify_user(alert).await;
    }
}

/// What a stop for `cause` records as what cut the job off, which its
/// rerun tells the user: none for load protection's.
fn cut_off_by(cause: JobStop) -> Option<String> {
    match cause {
        JobStop::Overload(_) => None,
        cause => Some(cause.to_string()),
    }
}

/// What Shoal's log says becomes of a job it stopped, whether the job its
/// runner took is `known` and its forge `cancelled` it.
fn rerun_outcome(known: bool, cancelled: bool) -> &'static str {
    match (known, cancelled) {
        (true, true) => "cancelled on its forge; reruns once its run has finished",
        (true, false) => "reruns once its run has finished",
        (false, _) => "not rerun, since the job it took is unknown",
    }
}

pub(crate) mod records;
#[cfg(test)]
mod tests;
